//! What a worker's next run is told of the messages that the run before gave and had no answer for: which of them the agent's own
//! conversation holds. The runner asks this once, before it gives the new run anything, and records the answer in the run's
//! first event, so that a runner killed in between asks again of the same conversation and comes to the same result.

use engine_ports::{ConversationAt, Conversations, Holding};
use worker_ports::MessageId;

/// What came of the turn that took the messages that are held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnAfter {
    /// The agent goes on with it by itself. Only a child can: a person's worker waits for the person.
    GoesOn,
    /// The conversation shows that the turn ended: what it took is answered.
    Over,
}

/// The answer, message by message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    /// The conversation holds them: the agent knows them, and they are not given again.
    pub held: Vec<MessageId>,
    /// The conversation does not hold them, or cannot say: the agent does not know them, and they are given again, with the same id.
    pub lacking: Vec<MessageId>,
    /// What came of the turn that took the held ones. Meaningless when none is held.
    pub turn: TurnAfter,
    /// What that turn answered, when it is over and the conversation has it.
    pub answer: Option<String>,
}

/// Asks the conversation at `at` which of `given_before` (the messages that a run before gave and did not see answered, by their
/// names) it holds: one rule for every worker. What it holds is skipped; all else, what it cannot say anything of too, is delivered.
/// Nothing is asked when there is nothing to ask about.
pub fn settle(
    conversations: &dyn Conversations,
    at: &ConversationAt,
    given_before: &[MessageId],
) -> Settled {
    let mut settled = Settled {
        held: Vec::new(),
        lacking: Vec::new(),
        turn: TurnAfter::GoesOn,
        answer: None,
    };
    if given_before.is_empty() {
        return settled;
    }
    let keys: Vec<String> = given_before.iter().map(ToString::to_string).collect();
    let looked = conversations.holds(at, &keys);
    for (message, holding) in given_before.iter().zip(looked.holding) {
        match holding {
            Holding::Holds => settled.held.push(message.clone()),
            Holding::Lacks => settled.lacking.push(message.clone()),
        }
    }
    if looked.turn_over {
        settled.turn = TurnAfter::Over;
        settled.answer = looked.answer;
    }
    settled
}

#[cfg(test)]
#[path = "settle.test.rs"]
mod tests;
