//! The list of the sessions, from the session's own events: one row for each session, moved on by a later event only.

use session::domain::{SessionEnded, SessionOpened, StartMade, StartRefused};

use crate::domain::*;
use crate::Views;

/// The projector holds the read model, a named type of its own.
#[derive(Clone, Debug, Default)]
pub struct DefaultWorkerList {
    pub views: Option<Views>,
}

fn failed(why: &angzarr_store_sqlite::sqlx::Error) -> Bug {
    Bug::new("session-views-write")
        .arg("why", why)
        .retryable(RetryableStatus::Unavailable)
}

fn sequence(ctx: &ProjectionContext) -> i64 {
    i64::try_from(ctx.sequence()).unwrap_or(i64::MAX)
}

impl WorkerList for DefaultWorkerList {
    async fn session_opened(
        &mut self,
        e: &SessionOpened,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .session_is(&e.opening.name, sequence(ctx), ("opened", "", ""))
            .await
            .map_err(|why| failed(&why))
    }

    async fn start_made(&mut self, e: &StartMade, ctx: &ProjectionContext) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .session_is(
                worker_rules::session_of(&e.launch.run),
                sequence(ctx),
                ("starting", "", ""),
            )
            .await
            .map_err(|why| failed(&why))
    }

    async fn start_refused(
        &mut self,
        e: &StartRefused,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .session_is(
                worker_rules::session_of(&e.run),
                sequence(ctx),
                ("refused", &format!("{:?}", e.why), &e.detail),
            )
            .await
            .map_err(|why| failed(&why))
    }

    async fn session_ended(
        &mut self,
        e: &SessionEnded,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .session_is(&e.session, sequence(ctx), ("ended", "", ""))
            .await
            .map_err(|why| failed(&why))
    }
}
