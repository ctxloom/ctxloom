//! DefaultToSession: what the worker records for its session is told to the session, whose name is the worker's and its number. The
//! policy sees the event alone, which names the worker and the session number.

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use session::domain::{
    ClearSession, EndSession, OpenSession, OpensAs, RecordStoreSetAside, SessionRoot, StartSession,
    StopSession,
};
use words_v2::domain::StartWhy;
use worker_v2::domain::{
    Asks, ClearAsked, CloseDelayed, MessageAccepted, MessagesLeft, PersonAnswered,
    SessionEndWanted, SessionWanted, Starts, StoreSetAside, WorkerResumed, WorkerStopped,
};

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

/// How the session begins, from what the worker says of the start.
pub fn opens_as(starts: Starts) -> OpensAs {
    match starts {
        Starts::WithMessage => OpensAs::WithMessage,
        Starts::AtOnce => OpensAs::AtOnce,
        Starts::Sleeps => OpensAs::Sleeping,
        _ => OpensAs::Resting,
    }
}

/// What the session is told of a store that was set aside: the run whose store it was, and whether the worker rests all the same. The
/// session decides by its own record whether that run was its last and whether it starts.
fn store_aside(e: &StoreSetAside) -> Option<RecordStoreSetAside> {
    (e.session != 0).then(|| RecordStoreSetAside {
        run: e.run.clone(),
        still_waits: e.still_waits,
    })
}

/// A start for a message: the session decides by its own state whether it is wanted (it runs, is being started, was given up or stopped).
/// `over_run` names the run that refused the message, if one did.
fn start_for_message(worker: &str, session: u32, over_run: &str) -> Said {
    if session == 0 {
        return Ok(Outputs::new());
    }
    Ok(Outputs::new().send_to(
        root_of(worker, session),
        StartSession {
            why: StartWhy::Message,
            yes: false,
            may_miss: false,
            over_run: over_run.to_owned(),
        },
    ))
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
                request: String::new(),
                yes: e.yes,
                may_miss: e.may_miss,
                opens_as: opens_as(e.starts),
                until: e.until,
                run_goes_on: e.run_goes_on.clone(),
            },
        ))
    }

    /// A message for which a start is wanted: the worker has no run for it, and nothing that rests it or waits for the next session.
    fn message_accepted(&self, e: &MessageAccepted, _: &PolicyContext) -> Said {
        if !e.start {
            return Ok(Outputs::new());
        }
        start_for_message(&e.name, e.session, "")
    }

    /// A run refused what was posted to it: a start is wanted, with the run that is over, if the worker does not rest.
    fn messages_left(&self, e: &MessagesLeft, _: &PolicyContext) -> Said {
        if !e.start {
            return Ok(Outputs::new());
        }
        start_for_message(&e.name, e.session, &e.run)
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
                over_run: String::new(),
            },
        ))
    }

    fn store_set_aside(&self, e: &StoreSetAside, _: &PolicyContext) -> Said {
        let Some(fact) = store_aside(e) else {
            return Ok(Outputs::new());
        };
        Ok(Outputs::new().send_to(root_of(&e.name, e.session), fact))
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
                over_run: String::new(),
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

    /// What the session refuses needs no answer: it is over, or it runs, or it is being started; the worker hears of its end.
    fn refused(&self, _: ToSessionCommand, _: ToSessionRefusal, _: &Refused) -> Result<(), Bug> {
        Ok(())
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}

#[cfg(test)]
#[path = "default_to_session.test.rs"]
mod tests;
