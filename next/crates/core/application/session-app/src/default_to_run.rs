//! DefaultToRun: a start that was made is the command that begins its run. The policy sees the event alone, which names the run.

use run_v2::domain::{BeginRun, EndRun, PostMessage, RunRoot, TookOver};
use session::domain::{ClearAsked, MessageTaken, RunTakenOver, StartMade};
use words_v2::domain::Ending;
use words_v2::domain::Item;

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultToRun;

/// The command that the start makes: the whole launch, and no run that it takes over from.
pub fn begin(event: &StartMade) -> (RunRoot, BeginRun) {
    (
        RunRoot::of(crate::run_root(&event.launch.run)),
        BeginRun {
            launch: event.launch.clone(),
            took_over: TookOver::default(),
        },
    )
}

/// The item that a message is, as the run holds it.
fn item_of(message: &words_v2::domain::Message) -> Item {
    Item {
        id: message.id.clone(),
        text: message.text.clone(),
        urgency: message.urgency,
        guidance: false,
        from: message.from.clone(),
        accepted: message.accepted,
    }
}

/// The commands that a take-over makes: each message that the session owes goes to the run that took over, which holds it until the
/// guidance is complete.
pub fn taken_over(event: &RunTakenOver) -> Vec<(RunRoot, PostMessage)> {
    event
        .owed
        .iter()
        .map(|message| {
            (
                RunRoot::of(crate::run_root(&event.run)),
                PostMessage {
                    items: vec![item_of(message)],
                },
            )
        })
        .collect()
}

/// The command that a message makes, if the session took it for a run that is to have it now: the message as the run holds it.
pub fn post(event: &MessageTaken) -> Option<(RunRoot, PostMessage)> {
    if event.run.is_empty() {
        return None;
    }
    Some((
        RunRoot::of(crate::run_root(&event.run)),
        PostMessage {
            items: vec![item_of(&event.message)],
        },
    ))
}

/// The end that a clear asks of the run it names: the run ends as cleared, when its turn has ended. A clear with no run asks nothing.
pub fn clear(event: &ClearAsked) -> Option<(RunRoot, EndRun)> {
    if event.run.is_empty() {
        return None;
    }
    Some((
        RunRoot::of(crate::run_root(&event.run)),
        EndRun {
            why: Ending::Cleared,
            until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        },
    ))
}

impl ToRun for DefaultToRun {
    fn clear_asked(
        &self,
        event: &ClearAsked,
        _: &PolicyContext,
    ) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(match clear(event) {
            Some((root, command)) => Outputs::new().send_to(root, command),
            None => Outputs::new(),
        })
    }

    fn run_taken_over(
        &self,
        event: &RunTakenOver,
        _: &PolicyContext,
    ) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(taken_over(event)
            .into_iter()
            .fold(Outputs::new(), |sent, (root, command)| {
                sent.send_to(root, command)
            }))
    }

    fn start_made(&self, event: &StartMade, _: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        // Once more, with only the later end: the run has been told to begin (SESSION-START-001).
        if event.again {
            return Ok(Outputs::new());
        }
        let (root, command) = begin(event);
        Ok(Outputs::new().send_to(root, command))
    }

    fn message_taken(
        &self,
        event: &MessageTaken,
        _: &PolicyContext,
    ) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(match post(event) {
            Some((root, command)) => Outputs::new().send_to(root, command),
            None => Outputs::new(),
        })
    }

    /// A run that has begun, or is over, refuses the command; nothing follows: the session has what it needs from what the run tells.
    fn refused(&self, _: ToRunCommand, _: ToRunRefusal, _: &Refused) -> Result<(), Bug> {
        Ok(())
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(Outputs::new())
    }
}

#[cfg(test)]
#[path = "default_to_run.test.rs"]
mod tests;
