//! DefaultToDaemon: what the run recorded and the session decides by, told to the session as facts, each with the time at which the
//! event was recorded (it can be told hours later). It sees the event alone; what it sends stands in the event.

use run_v2::domain::{
    AgentStarted, ModelChosen, RunEnded, RunPrepared, TitleMade, TurnEnded, TurnStarted,
};
use session::domain::{
    RecordFirstWords, RecordMessagesSettled, RecordModelChosen, RecordRunEnded, RecordRunStarted,
    RecordTitle, SessionRoot, TitleBy,
};

use crate::domain::*;
use crate::session_of;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultToDaemon;

fn root_of(run: &str) -> SessionRoot {
    SessionRoot::of(angzarr_embedded::v1::Uuid::from_bytes(
        worker_rules::session_root(session_of(run)),
    ))
}

/// The fact that the agent has started.
pub fn started(event: &AgentStarted) -> RecordRunStarted {
    RecordRunStarted {
        run: event.run.clone(),
        conversation: event.conversation.clone(),
    }
}

/// The fact that these messages are done with, or none if there are none.
pub fn settled(run: &str, ids: &[String]) -> Option<RecordMessagesSettled> {
    (!ids.is_empty()).then(|| RecordMessagesSettled {
        run: run.to_owned(),
        ids: ids.to_vec(),
    })
}

/// The fact that the run has ended, with the moment the event was recorded.
pub fn ended(event: &RunEnded, when: angzarr_embedded::Timestamp) -> RecordRunEnded {
    RecordRunEnded {
        run: event.run.clone(),
        how: event.how,
        code: event.code,
        signal: event.signal,
        goes_on_as: event.goes_on_as.clone(),
        store_damaged: false,
        unreadable: String::new(),
        limit_until: event.until,
        differs: event.differs.clone(),
        unanswered: event.unanswered.clone(),
        cut_on_purpose: event.cut_on_purpose,
        turn_completed: event.turn_completed,
        turn_cut: event.turn_cut,
        when,
    }
}

impl ToDaemon for DefaultToDaemon {
    fn agent_started(
        &self,
        event: &AgentStarted,
        _: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(Outputs::new().send_to(root_of(&event.run), started(event)))
    }

    fn run_prepared(
        &self,
        event: &RunPrepared,
        _: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(match settled(&event.run, &event.answered) {
            Some(fact) => Outputs::new().send_to(root_of(&event.run), fact),
            None => Outputs::new(),
        })
    }

    fn turn_ended(
        &self,
        event: &TurnEnded,
        _: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(match settled(&event.run, &event.settles) {
            Some(fact) => Outputs::new().send_to(root_of(&event.run), fact),
            None => Outputs::new(),
        })
    }

    fn title_made(
        &self,
        event: &TitleMade,
        _: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(Outputs::new().send_to(
            root_of(&event.run),
            RecordTitle {
                title: event.title.clone(),
                by: TitleBy::Program,
            },
        ))
    }

    fn model_chosen(
        &self,
        event: &ModelChosen,
        _: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(Outputs::new().send_to(
            root_of(&event.run),
            RecordModelChosen {
                run: event.run.clone(),
                model: event.model.clone(),
                effort: event.effort.clone(),
            },
        ))
    }

    fn turn_started(
        &self,
        event: &TurnStarted,
        _: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(if event.first_words {
            Outputs::new().send_to(
                root_of(&event.run),
                RecordFirstWords {
                    run: event.run.clone(),
                    beginning: event.typed.clone(),
                },
            )
        } else {
            Outputs::new()
        })
    }

    fn run_ended(
        &self,
        event: &RunEnded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(Outputs::new().send_to(root_of(&event.run), ended(event, ctx.recorded_at())))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Result<Outputs<ToDaemonSends>, Bug> {
        Ok(Outputs::new())
    }
}

#[cfg(test)]
#[path = "default_to_daemon.test.rs"]
mod tests;
