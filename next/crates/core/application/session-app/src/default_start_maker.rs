//! DefaultStartMaker: the start that the session wants is read and judged, and what came of it is a fact into the same session. A second
//! try (the reactor is asked again after a kill) reads again, and the first result counts: the session records a start that it no longer
//! wants as nothing.

use angzarr_embedded::markup::AggregateRoot as _;
use run_v2::domain::{PostMessage, RunRoot};
use session::domain::{
    RecordStartMade, RecordStartRefused, RunTakenOver, SessionRoot, StartWanted,
};
use words_v2::domain::{Item, Piece, RefusedWhy, Setup, StartWhy, Urgency};

use crate::domain::*;
use crate::making::{compose, Refused, StartMaking};

/// The reading is a field that only a reading fills: there is no value without one but the one that angzarr's generated `register()`
/// forces on every handler (it is never called by us), and that one refuses every start with its own code, so that it is never silent.
#[derive(Clone, Debug, Default)]
pub struct DefaultStartMaker {
    pub making: StartMaking,
}

/// The fact that refuses the start.
pub fn refusal(run: &str, refused: Refused) -> RecordStartRefused {
    let (why, detail, yes_would_allow) = match refused {
        Refused::Role { detail, .. } => (RefusedWhy::RoleRefused, detail, false),
        Refused::NeedsTheHost { detail } => (RefusedWhy::NeedsTheHost, detail, true),
        Refused::Other { detail } => (RefusedWhy::Other, detail, false),
    };
    RecordStartRefused {
        run: run.to_owned(),
        why,
        detail,
        yes_would_allow,
    }
}

/// What a run that took over after a typed clear is given: the present guidance that it does not hold, by content id, each as an item of
/// guidance. A run that lacks nothing gets a post with no item, which says that its guidance is complete, and that the messages that wait
/// for it may be given.
pub fn lacking(held: &[String], present: Vec<Piece>) -> PostMessage {
    PostMessage {
        items: present
            .into_iter()
            .filter(|piece| !held.contains(&piece.id))
            .map(|piece| Item {
                id: piece.id,
                text: piece.text,
                urgency: Urgency::Wake,
                guidance: true,
                from: String::new(),
                accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
                passed_before: false,
            })
            .collect(),
        // Guidance is of no worker: a refusal of it needs no run's name.
        run: String::new(),
    }
}

/// The start that a take-over is judged as: the role of the session it opened, read as it is now.
fn judged_as(event: &RunTakenOver) -> StartWanted {
    StartWanted {
        again: false,
        run: event.run.clone(),
        why: StartWhy::Restart,
        opening: event.opening.clone(),
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        yes: false,
        may_miss: false,
        conversation: event.conversation.clone(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        for_message: false,
    }
}

impl StartMaker for DefaultStartMaker {
    async fn run_taken_over_verdict(
        &self,
        _: &RunTakenOver,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartMakerSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    /// The guidance that the run lacks is read as the library has it now, and sent straight to the run, whatever it comes to: the answer
    /// that its guidance is complete is what lets the messages that wait go on. A role that cannot be read leaves the run as it is.
    async fn run_taken_over(
        &self,
        event: &RunTakenOver,
        _: &ReactorContext,
    ) -> Result<Outputs<StartMakerSends>, Bug> {
        let making = self.making.making();
        let wanted = judged_as(event);
        let present = tokio::task::spawn_blocking(move || {
            making
                .judge(&wanted)
                .map(|admitted| admitted.guidance)
                .unwrap_or_default()
        })
        .await
        .map_err(|_| Bug::new("session-app-making-did-not-end"))?;
        Ok(Outputs::new().send_to(
            RunRoot::of(crate::run_root(&event.run)),
            lacking(&event.guidance, present),
        ))
    }

    async fn start_wanted_verdict(
        &self,
        _: &StartWanted,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartMakerSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn start_wanted(
        &self,
        event: &StartWanted,
        ctx: &ReactorContext,
    ) -> Result<Outputs<StartMakerSends>, Bug> {
        // Once more, with only the later end: the first reading counts, and nothing is made twice (SESSION-START-001).
        if event.again {
            return Ok(Outputs::new());
        }
        let making = self.making.making();
        let wanted = event.clone();
        let read = tokio::task::spawn_blocking(move || {
            making.admit(&wanted).map(|admitted| (wanted, admitted))
        })
        .await
        .map_err(|_| Bug::new("session-app-making-did-not-end"))?;
        let root = SessionRoot::of(ctx.source_root().clone());
        Ok(match read {
            Ok((wanted, admitted)) => Outputs::new().send_to(
                root,
                RecordStartMade {
                    run: wanted.run.clone(),
                    launch: compose(&wanted, admitted),
                },
            ),
            Err(refused) => Outputs::new().send_to(root, refusal(&event.run, refused)),
        })
    }

    /// A run that is over refuses what it is posted: nothing follows, the session has what it needs from the end.
    async fn refused_verdict(
        &self,
        _: StartMakerCommand,
        _: StartMakerRefusal,
        _: &ReactorContext,
    ) -> Result<Verdict<Option<StartMakerCompensation>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn refused(
        &self,
        _: StartMakerCommand,
        _: StartMakerRefusal,
        _: &ReactorContext,
    ) -> Result<Option<StartMakerCompensation>, Bug> {
        Ok(None)
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartMakerSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StartMakerSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }
}

#[cfg(test)]
#[path = "default_start_maker.test.rs"]
mod tests;
