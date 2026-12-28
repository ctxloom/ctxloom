//! RUN-FEED-001: the next run is told, of what the run before gave and did not see answered, what the agent's conversation holds.

use std::path::PathBuf;
use std::sync::Mutex;

use worker_ports::{LaunchVariables, Looked};

use super::*;

/// A conversation that holds what it is told to, and remembers what it was asked.
struct Holds {
    holding: Vec<Holding>,
    turn_over: bool,
    asked: Mutex<Vec<Vec<String>>>,
}

impl Conversations for Holds {
    fn holds(&self, _: &ConversationAt, ids: &[String]) -> Looked {
        self.asked.lock().unwrap().push(ids.to_vec());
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
        home: PathBuf::from("/home"),
        directory: PathBuf::from("/work"),
        conversation: "c1".into(),
    }
}

fn ids(names: &[&str]) -> Vec<MessageId> {
    names.iter().map(|n| MessageId::from(*n)).collect()
}

fn worker() -> WorkerName {
    WorkerName::from("brave-otter")
}

/// Each message is sorted by what the conversation says, and the question is put in the program's own ids.
#[test]
fn what_is_held_is_taken_what_is_lacking_is_new_and_what_cannot_be_said_stays_as_it_was() {
    let conversation = holds(&[Holding::Holds, Holding::Lacks, Holding::CannotSay], false);
    let settled = settle(
        &conversation,
        &at(),
        &worker(),
        WorkerAt::Pipes,
        &ids(&["m1", "m2", "m3"]),
    );
    assert_eq!(settled.held, ids(&["m1"]));
    assert_eq!(settled.lacking, ids(&["m2"]));
    assert_eq!(settled.turn, TurnAfter::GoesOn);
    let asked = conversation.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [["m1", "m2", "m3"]
            .map(|m| program_id(&worker(), &MessageId::from(m)))
            .to_vec()]
    );
}

/// Nothing given before: nothing is asked.
#[test]
fn nothing_is_asked_when_nothing_was_given_before() {
    let conversation = holds(&[], false);
    let settled = settle(&conversation, &at(), &worker(), WorkerAt::Pipes, &[]);
    assert!(settled.held.is_empty() && settled.lacking.is_empty());
    assert!(conversation.asked.lock().unwrap().is_empty());
}

/// A person's worker is fed through a hook, and the texts carry no id of ours: what its conversation lacks says nothing. It is never
/// asked, and every message stays as the run before left it.
#[test]
fn a_terminal_is_never_asked_and_nothing_is_said_of_its_messages() {
    let conversation = holds(&[Holding::Lacks, Holding::Holds], true);
    let settled = settle(
        &conversation,
        &at(),
        &worker(),
        WorkerAt::Terminal,
        &ids(&["m1", "m2"]),
    );
    assert!(settled.held.is_empty() && settled.lacking.is_empty());
    assert!(conversation.asked.lock().unwrap().is_empty());
}

/// A turn that the conversation shows over is over, and one that is cut is gone on with by the child.
#[test]
fn the_turn_that_took_the_held_messages_is_over_or_goes_on() {
    for (over, turn) in [(false, TurnAfter::GoesOn), (true, TurnAfter::Over)] {
        let conversation = holds(&[Holding::Holds], over);
        let settled = settle(
            &conversation,
            &at(),
            &worker(),
            WorkerAt::Pipes,
            &ids(&["m1"]),
        );
        assert_eq!(settled.turn, turn, "over {over}");
        assert_eq!(
            settled.answer.is_some(),
            over,
            "the answer comes with a turn that is over"
        );
    }
}
