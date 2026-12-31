//! The list of the sessions, from the session's own events: one row for each session, moved on by a later event only.

use session::domain::{
    RunEnded, RunStarted, RunTakenOver, RunnerEndWanted, RunnerLost, SessionEnded, SessionOpened,
    StartMade, StartRefused,
};
use worker_v2::domain::{
    CloseAsked, CloseFailed, MessageAccepted, MessagesLeft, MessagesPassedOn, SessionWanted,
    StoreDamaged, StoreSetAside, WorkerClosed, WorkerHalted, WorkerOpened, WorkerResumed,
    WorkerSetUp, WorkerStopped, WorktreeMade, WorktreeRefused,
};

use crate::Patch;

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

impl DefaultWorkerList {
    /// The state and the damaged flag in one write: a read between the two would see the one without the other.
    async fn state_and_damaged(
        &self,
        name: &str,
        ctx: &ProjectionContext,
        state: (&str, &str),
        damaged: bool,
    ) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .worker_damaged_is(name, sequence(ctx), state, damaged)
            .await
            .map_err(|why| failed(&why))
    }

    async fn look(&self, run: &str, phase: &str, ctx: &ProjectionContext) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .look_is(run, phase, sequence(ctx))
            .await
            .map_err(|why| failed(&why))
    }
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
            .map_err(|why| failed(&why))?;
        // The run that goes on in it after a typed clear is looked at from now: its runner holds the lock already, and if that runner is
        // lost before the run has begun, nothing else would tell it.
        if e.run_goes_on.is_empty() {
            return Ok(());
        }
        self.look(&e.run_goes_on, "running", ctx).await
    }

    async fn start_made(&mut self, e: &StartMade, ctx: &ProjectionContext) -> Result<(), Bug> {
        // Once more, with only the later end: the list has the start (SESSION-START-001).
        if e.again {
            return Ok(());
        }
        // The run is looked at from its start: its runner is lost the moment it has held the lock and let go of it.
        self.look(&e.launch.run, "starting", ctx).await?;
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

    /// The runs whose runners the daemon looks at, by the session's phase: running, ending, settling.
    async fn run_started(&mut self, e: &RunStarted, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.look(&e.run, "running", ctx).await
    }

    /// A run that goes on after a typed clear has its agent, and its runner is looked at as one that runs.
    async fn run_taken_over(
        &mut self,
        e: &RunTakenOver,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.look(&e.run, "running", ctx).await
    }

    async fn runner_end_wanted(
        &mut self,
        e: &RunnerEndWanted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.look(&e.run, "ending", ctx).await
    }

    async fn runner_lost(&mut self, e: &RunnerLost, ctx: &ProjectionContext) -> Result<(), Bug> {
        // Once more, with only the later end: the list has it already (SESSION-START-001).
        if e.again {
            return Ok(());
        }
        self.look(&e.run, "settling", ctx).await
    }

    async fn run_ended(&mut self, e: &RunEnded, ctx: &ProjectionContext) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .look_over(&e.run, sequence(ctx))
            .await
            .map_err(|why| failed(&why))?;
        // A run that ended before it began (its runner never came) leaves no row of its own: the session's row must not stay at
        // "starting". A start that follows sets it again, being later.
        views
            .session_is(
                worker_rules::session_of(&e.run),
                sequence(ctx),
                ("resting", "", ""),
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
            .looks_over_session(&e.session)
            .await
            .map_err(|why| failed(&why))?;
        views
            .session_is(&e.session, sequence(ctx), ("ended", "", ""))
            .await
            .map_err(|why| failed(&why))
    }

    async fn worker_opened(
        &mut self,
        e: &WorkerOpened,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(
            &e.name,
            ctx,
            Patch::Opened {
                role: &e.role,
                kind: &format!("{:?}", e.kind),
                orchestrator: &e.orchestrator,
                title: &e.title,
                directory: &e.directory,
            },
        )
        .await
    }

    async fn session_wanted(
        &mut self,
        e: &SessionWanted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let worker = e.opening.worker.clone();
        // What the worker is by this: one that starts is running, one that rests rests, one that sleeps has been stopped.
        let state = match e.starts {
            worker_v2::domain::Starts::Rests => "resting",
            worker_v2::domain::Starts::Sleeps => "stopped",
            _ => "running",
        };
        self.worker(&worker, ctx, Patch::Session(e.number, state))
            .await
    }

    async fn message_accepted(
        &mut self,
        e: &MessageAccepted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        // A message that goes to no run waits for the next one.
        if e.run.is_empty() {
            return self.worker(&e.name, ctx, Patch::Waiting).await;
        }
        self.worker(&e.name, ctx, Patch::Accepted).await
    }

    async fn messages_passed_on(
        &mut self,
        e: &MessagesPassedOn,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        // All that was owed is with a run: nothing waits for one.
        self.worker(&e.name, ctx, Patch::Waits(0)).await
    }

    async fn messages_left(
        &mut self,
        e: &MessagesLeft,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        // The run refused: what was posted to it waits again, for the next one.
        self.worker(&e.name, ctx, Patch::Waiting).await
    }

    async fn worker_stopped(
        &mut self,
        e: &WorkerStopped,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::State("stopped", "")).await
    }

    async fn worker_resumed(
        &mut self,
        e: &WorkerResumed,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::State("resting", "")).await
    }

    async fn worker_set_up(&mut self, e: &WorkerSetUp, ctx: &ProjectionContext) -> Result<(), Bug> {
        let worker = worker_rules::run_worker(&e.run).to_owned();
        self.worker(&worker, ctx, Patch::SetUp).await
    }

    async fn worker_halted(
        &mut self,
        e: &WorkerHalted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(
            &e.name,
            ctx,
            Patch::State("halted", &format!("{:?}", e.why)),
        )
        .await
    }

    async fn worktree_made(
        &mut self,
        e: &WorktreeMade,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::Directory(&e.directory))
            .await
    }

    async fn worktree_refused(
        &mut self,
        e: &WorktreeRefused,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::State("no worktree", &e.why))
            .await
    }

    async fn store_damaged(
        &mut self,
        e: &StoreDamaged,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.state_and_damaged(&e.name, ctx, ("damaged", &e.why), true)
            .await
    }

    async fn store_set_aside(
        &mut self,
        e: &StoreSetAside,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.state_and_damaged(&e.name, ctx, ("resting", ""), false)
            .await
    }

    /// A close that waits for the run that ends, or for the children: the worker is closing until it is closed or the close fails.
    async fn close_asked(&mut self, e: &CloseAsked, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::State("closing", "")).await
    }

    async fn close_failed(&mut self, e: &CloseFailed, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::State("resting", "")).await
    }

    async fn worker_closed(
        &mut self,
        e: &WorkerClosed,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.worker(&e.name, ctx, Patch::State("closed", "")).await
    }
}

impl DefaultWorkerList {
    async fn worker(
        &self,
        name: &str,
        ctx: &ProjectionContext,
        patch: Patch<'_>,
    ) -> Result<(), Bug> {
        let views = self
            .views
            .as_ref()
            .ok_or_else(|| Bug::new("session-views-without-views"))?;
        views
            .worker_is(name, sequence(ctx), patch)
            .await
            .map_err(|why| failed(&why))
    }
}
