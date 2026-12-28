//! What a worker's next run is told of the messages that the run before gave and had no answer for: which of them the agent's own
//! conversation holds. The runner asks this once, before it gives the new run anything, and records the answer in the run's
//! first event, so that a runner killed in between asks again of the same conversation and comes to the same result.

use worker_ports::{ConversationAt, Conversations, Holding, MessageId, WorkerAt, WorkerName};

use crate::program_id;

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
    /// The conversation does not hold them: the agent does not know them, and they are given as if for the first time.
    pub lacking: Vec<MessageId>,
    /// What came of the turn that took the held ones. Meaningless when none is held.
    pub turn: TurnAfter,
    /// What that turn answered, when it is over and the conversation has it.
    pub answer: Option<String>,
}

/// Asks the conversation at `at` which of `given_before` (the messages that a run before gave and did not see answered, by their
/// names) it holds. A message that the conversation cannot say anything of is in neither list: it stays as the run before left it,
/// marked as a retry. Nothing is asked when there is nothing to ask about.
pub fn settle(
    conversations: &dyn Conversations,
    at: &ConversationAt,
    worker: &WorkerName,
    placed: WorkerAt,
    given_before: &[MessageId],
) -> Settled {
    let mut settled = Settled {
        held: Vec::new(),
        lacking: Vec::new(),
        turn: TurnAfter::GoesOn,
        answer: None,
    };
    // A person's worker is fed by a hook, and what it is given carries no id of ours: that a message is not in its conversation says
    // nothing, so nothing is asked and nothing is said.
    if given_before.is_empty() || placed == WorkerAt::Terminal {
        return settled;
    }
    let ids: Vec<String> = given_before.iter().map(|m| program_id(worker, m)).collect();
    let looked = conversations.holds(at, &ids);
    for (message, holding) in given_before.iter().zip(looked.holding) {
        match holding {
            Holding::Holds => settled.held.push(message.clone()),
            Holding::Lacks => settled.lacking.push(message.clone()),
            Holding::CannotSay => {}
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
