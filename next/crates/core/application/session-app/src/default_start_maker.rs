//! DefaultStartMaker: the start that the session wants is read and judged, and what came of it is a fact into the same session. A second
//! try (the reactor is asked again after a kill) reads again, and the first result counts: the session records a start that it no longer
//! wants as nothing.

use angzarr_embedded::markup::AggregateRoot as _;
use session::domain::{RecordStartMade, RecordStartRefused, SessionRoot, StartWanted};
use words_v2::domain::RefusedWhy;

use crate::domain::*;
use crate::making::{compose, Refused, StartMaking};

#[derive(Clone, Debug, Default)]
pub struct DefaultStartMaker {
    pub making: Option<StartMaking>,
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

impl StartMaker for DefaultStartMaker {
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
        let making = self
            .making
            .as_ref()
            .ok_or_else(|| Bug::new("session-app-without-making"))?
            .making();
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
