//! DefaultToSession: what the worker records for its session is told to the session, whose name is the worker's and its number. The
//! policy sees the event alone, which names the worker and the session number.

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use session::domain::{
    ClearSession, EndSession, OpenSession, OpensAs, SessionRoot, StartSession, StopSession,
    TakeMessage,
};
use session::domain::{SessionIsOver, TooMuchWaiting};
use words_v2::domain::{Message, StartWhy};
use worker_v2::domain::{
    Asks, ClearAsked, CloseDelayed, MessageAccepted, MessagesPassedOn, PersonAnswered,
    SessionEndWanted, SessionWanted, Starts, StoreSetAside, WorkerResumed, WorkerStopped,
};
use worker_v2::domain::{RecordMessageTurnedDown, RecordMessagesReturned, TurnDownWhy};

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultToSession;

type Said = Result<Outputs<ToSessionSends>, Bug>;

/// The session `number` of the worker `worker`: `<worker>.<number>`.
pub fn session_name(worker: &str, number: u32) -> String {
    format!("{worker}.{number}")
}

/// The root of that session's stream.
pub fn root_of(worker: &str, number: u32) -> SessionRoot {
    SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(&session_name(
        worker, number,
    ))))
}

/// The number at the end of a session's name.
fn number_of(session: &str) -> u32 {
    session
        .rsplit('.')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// How the session begins, from what the worker says of the start.
pub fn opens_as(starts: Starts) -> OpensAs {
    match starts {
        Starts::WithMessage => OpensAs::WithMessage,
        Starts::AtOnce => OpensAs::AtOnce,
        Starts::Sleeps => OpensAs::Sleeping,
        _ => OpensAs::Resting,
    }
}

fn takes(worker: &str, session: u32, messages: Vec<Message>) -> Said {
    let mut out = Outputs::new();
    if session == 0 {
        return Ok(out);
    }
    for message in messages {
        out = out.send_to(root_of(worker, session), TakeMessage { message, session });
    }
    Ok(out)
}

impl ToSession for DefaultToSession {
    fn session_wanted(&self, e: &SessionWanted, _: &PolicyContext) -> Said {
        let name = e.opening.name.clone();
        Ok(Outputs::new().send_to(
            SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(&name))),
            OpenSession {
                opening: e.opening.clone(),
                setup: e.setup.clone(),
                title: e.title.clone(),
                messages: e.messages.clone(),
                yes: e.yes,
                may_miss: e.may_miss,
                opens_as: opens_as(e.starts),
                until: e.until,
                run_goes_on: e.run_goes_on.clone(),
            },
        ))
    }

    fn message_accepted(&self, e: &MessageAccepted, _: &PolicyContext) -> Said {
        takes(&e.name, e.session, vec![e.message.clone()])
    }

    fn messages_passed_on(&self, e: &MessagesPassedOn, _: &PolicyContext) -> Said {
        takes(&e.name, e.session, e.messages.clone())
    }

    fn worker_stopped(&self, e: &WorkerStopped, _: &PolicyContext) -> Said {
        if e.session == 0 {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(root_of(&e.name, e.session), StopSession { until: e.until }))
    }

    fn worker_resumed(&self, e: &WorkerResumed, _: &PolicyContext) -> Said {
        if e.session == 0 || e.held {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            root_of(&e.name, e.session),
            StartSession {
                why: StartWhy::Resume,
                yes: e.yes,
                may_miss: e.may_miss,
            },
        ))
    }

    fn store_set_aside(&self, e: &StoreSetAside, _: &PolicyContext) -> Said {
        if e.session == 0 || e.still_waits {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            root_of(&e.name, e.session),
            StartSession {
                why: StartWhy::StoreAside,
                yes: false,
                may_miss: false,
            },
        ))
    }

    fn person_answered(&self, e: &PersonAnswered, _: &PolicyContext) -> Said {
        if e.what != Asks::Host || e.answer != "yes" || e.session == 0 || e.held {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            root_of(&e.name, e.session),
            StartSession {
                why: StartWhy::Yes,
                yes: true,
                may_miss: false,
            },
        ))
    }

    fn clear_asked(&self, e: &ClearAsked, _: &PolicyContext) -> Said {
        Ok(Outputs::new().send_to(root_of(&e.name, e.session), ClearSession {}))
    }

    fn session_end_wanted(&self, e: &SessionEndWanted, _: &PolicyContext) -> Said {
        Ok(Outputs::new().send_to(root_of(&e.name, e.session), EndSession { until: e.until }))
    }

    fn close_delayed(&self, e: &CloseDelayed, _: &PolicyContext) -> Said {
        if e.session == 0 {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(root_of(&e.name, e.session), EndSession { until: e.until }))
    }

    /// What the session refuses comes back to the worker: a message to a session that is over is returned, whole, to be passed on to a
    /// newer one; one that is too much is turned down, and its sender is told.
    fn refused(
        &self,
        command: ToSessionCommand,
        refusal: ToSessionRefusal,
        _: &Refused,
    ) -> Result<Option<ToSessionCompensation>, Bug> {
        Ok(match (command, refusal) {
            (
                ToSessionCommand::OpenSession(c),
                ToSessionRefusal::SessionIsOver(SessionIsOver {}),
            ) => Some(
                RecordMessagesReturned {
                    session: number_of(&c.opening.name),
                    messages: c.messages,
                }
                .into(),
            ),
            (
                ToSessionCommand::TakeMessage(c),
                ToSessionRefusal::SessionIsOver(SessionIsOver {}),
            ) => Some(
                RecordMessagesReturned {
                    session: c.session,
                    messages: vec![c.message],
                }
                .into(),
            ),
            (
                ToSessionCommand::TakeMessage(c),
                ToSessionRefusal::TooMuchWaiting(TooMuchWaiting {}),
            ) => Some(
                RecordMessageTurnedDown {
                    message: c.message,
                    why: TurnDownWhy::TooMuchWaiting,
                }
                .into(),
            ),
            // Every other command that is refused is of a session that is over or that runs: nothing is owed.
            _ => None,
        })
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}
