//! The list of the workers: one row for each worker, and one for each of its runs. A row changes only when its sequence is behind the
//! event's, so an event told again changes nothing.

use angzarr_store_sqlite::sqlx::{self, SqlitePool};
use worker_rules::run_number;

use words::domain::{Ending, TurnEnd};
use worker::domain::{
    AgentStarted, ClearWished, CloseAsked, HandedOver, LimitWaiting, RestartDue, RunEnded,
    RunWished, RunnerConnected, StopWished, TitleSet, TurnDone, WorkerClosed, WorkerGivenUp,
    WorkerOpened, WorkerStopped, WorktreeRecord,
};

use crate::domain::*;
use crate::table::{failed, pool_of, root_of, sequence_of, Change, V};

/// `Default` is what the generated `register()` asks of every projector; a list with no pool fails each event as a bug.
#[derive(Clone, Debug, Default)]
pub struct DefaultWorkerList {
    pub pool: Option<SqlitePool>,
}

fn change<'a>(sets: Vec<(&'static str, V)>, root_key: &'a str) -> Change<'a> {
    Change {
        table: "worker_list",
        sets,
        raw: Vec::new(),
        only: None,
        key: root_key,
    }
}

/// The worker's name from the id of one of its runs: what comes before the number.
fn worker_of(run: &str) -> &str {
    run.rsplit_once('.').map_or(run, |(worker, _)| worker)
}

impl DefaultWorkerList {
    async fn row(
        &self,
        ctx: &ProjectionContext,
        sets: Vec<(&'static str, V)>,
        raw: Vec<String>,
        only: Option<(&'static str, V)>,
    ) -> Result<(), Bug> {
        let mut c = change(sets, "root");
        c.raw = raw;
        c.only = only;
        c.apply(pool_of(self.pool.as_ref())?, ctx, "worker-list-write")
            .await
    }
}

impl WorkerList for DefaultWorkerList {
    async fn worker_opened(
        &mut self,
        e: &WorkerOpened,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let (folder, branch) = match &e.worktree.record {
            WorktreeRecord::Made(made) => (made.folder.clone(), made.branch.clone()),
            WorktreeRecord::Without(without) => (without.folder.clone(), String::new()),
        };
        sqlx::query(
            "INSERT OR IGNORE INTO worker_list (root, sequence, name, kind, orchestrator, role, program, model, folder, branch, title, prompts_off)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(root_of(ctx))
        .bind(sequence_of(ctx))
        .bind(&e.name)
        .bind(i64::from(i32::from(e.kind)))
        .bind(&e.orchestrator)
        .bind(&e.loadout.role)
        .bind(&e.loadout.program)
        .bind(&e.loadout.model)
        .bind(folder)
        .bind(branch)
        .bind(&e.title)
        .bind(i64::from(e.prompts_off_on_host))
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map(|_| ())
        .map_err(|why| failed("worker-list-write", &why))
    }

    async fn run_wished(&mut self, e: &RunWished, ctx: &ProjectionContext) -> Result<(), Bug> {
        let number = run_number(worker_of(&e.run), &e.run).map_or(0, i64::from);
        sqlx::query(
            "INSERT OR IGNORE INTO worker_runs (root, run, number, since, sequence) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(root_of(ctx))
        .bind(&e.run)
        .bind(number)
        .bind(e.since.as_second())
        .bind(sequence_of(ctx))
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map_err(|why| failed("worker-list-write", &why))?;
        self.row(
            ctx,
            vec![
                ("run", e.run.clone().into()),
                ("run_number", number.into()),
                ("live", true.into()),
                ("connected", false.into()),
                ("unanswered", 0.into()),
                ("stopping", false.into()),
                ("stopped", false.into()),
                ("given_up", false.into()),
                ("due_at", 0.into()),
                ("limit_hit", false.into()),
                ("since", e.since.as_second().into()),
            ],
            Vec::new(),
            None,
        )
        .await
    }

    async fn runner_connected(
        &mut self,
        e: &RunnerConnected,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let epoch = angzarr_embedded::Timestamp::UNIX_EPOCH;
        // From the moment its runner reported, by the runner's clock; a fact that names none leaves the wish's.
        if e.at != epoch {
            sqlx::query("UPDATE worker_runs SET since = ? WHERE root = ? AND run = ?")
                .bind(e.at.as_second())
                .bind(root_of(ctx))
                .bind(&e.run)
                .execute(pool_of(self.pool.as_ref())?)
                .await
                .map_err(|why| failed("worker-list-write", &why))?;
        }
        let mut sets = vec![("connected", true.into())];
        if e.at != epoch {
            sets.push(("since", e.at.as_second().into()));
        }
        self.row(ctx, sets, Vec::new(), Some(("run", e.run.clone().into())))
            .await
    }

    async fn agent_started(
        &mut self,
        e: &AgentStarted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![("conversation", e.conversation.clone().into())],
            Vec::new(),
            None,
        )
        .await
    }

    async fn handed_over(&mut self, e: &HandedOver, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.row(
            ctx,
            Vec::new(),
            vec!["unanswered = unanswered + 1".to_owned()],
            Some(("run", e.run.clone().into())),
        )
        .await
    }

    async fn turn_done(&mut self, e: &TurnDone, ctx: &ProjectionContext) -> Result<(), Bug> {
        let n = e.messages.len();
        // A turn that was cut on purpose is done, as the worker's own mailbox has it: what it held is not waited for, and the worker that
        // has nothing else is idle. A usage limit answers nothing.
        if e.how == TurnEnd::Cut {
            return self
                .row(
                    ctx,
                    Vec::new(),
                    vec![format!("unanswered = MAX(0, unanswered - {n})")],
                    Some(("run", e.run.clone().into())),
                )
                .await;
        }
        if !matches!(e.how, TurnEnd::Answered | TurnEnd::Failed) {
            return Ok(());
        }
        self.row(
            ctx,
            vec![("tries", 0.into())],
            vec![
                format!("unanswered = MAX(0, unanswered - {n})"),
                // A program that waited out its limit has gone on: a turn that ends in a live run says so.
                "limit_hit = CASE WHEN live = 1 THEN 0 ELSE limit_hit END".to_owned(),
                "due_at = CASE WHEN live = 1 THEN 0 ELSE due_at END".to_owned(),
            ],
            Some(("run", e.run.clone().into())),
        )
        .await
    }

    /// The program waits out its limit: shown as at it, until when it said (the restart's own columns, which a live worker has none of).
    async fn limit_waiting(
        &mut self,
        e: &LimitWaiting,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![("limit_hit", true.into()), ("due_at", e.until.into())],
            Vec::new(),
            Some(("run", e.run.clone().into())),
        )
        .await
    }

    async fn run_ended(&mut self, e: &RunEnded, ctx: &ProjectionContext) -> Result<(), Bug> {
        let pool = pool_of(self.pool.as_ref())?;
        sqlx::query(
            "UPDATE worker_runs SET until = ?, ended = 1, ending = ?, code = ?, signal = ?, cause = ?, detail = ?
             WHERE root = ? AND run = ? AND ended = 0",
        )
        .bind(e.at.as_second())
        .bind(i64::from(i32::from(e.ending)))
        .bind(i64::from(e.code))
        .bind(i64::from(e.signal))
        .bind(i64::from(i32::from(e.cause)))
        .bind(&e.detail)
        .bind(root_of(ctx))
        .bind(&e.run)
        .execute(pool)
        .await
        .map_err(|why| failed("worker-list-write", &why))?;
        self.row(
            ctx,
            vec![
                ("live", false.into()),
                ("connected", false.into()),
                ("unanswered", 0.into()),
                ("stopping", false.into()),
                ("limit_hit", (e.ending == Ending::Limit).into()),
                // What a limit that was waited out left; a restart that follows sets its own.
                ("due_at", 0.into()),
            ],
            Vec::new(),
            Some(("run", e.run.clone().into())),
        )
        .await
    }

    /// The title of the conversation, whoever made it.
    async fn title_set(&mut self, e: &TitleSet, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![("title", e.title.clone().into())],
            Vec::new(),
            None,
        )
        .await
    }

    /// The conversation is over, and so is what described it: the next one is titled from its own first message.
    async fn clear_wished(&mut self, _: &ClearWished, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.row(ctx, vec![("title", "".into())], Vec::new(), None)
            .await
    }

    async fn restart_due(&mut self, e: &RestartDue, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![
                ("due_at", e.at.as_second().into()),
                ("tries", i64::from(e.tries).into()),
            ],
            Vec::new(),
            None,
        )
        .await
    }

    async fn worker_given_up(
        &mut self,
        e: &WorkerGivenUp,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![
                ("given_up", true.into()),
                ("due_at", 0.into()),
                ("tries", i64::from(e.tries).into()),
            ],
            Vec::new(),
            None,
        )
        .await
    }

    async fn stop_wished(&mut self, e: &StopWished, ctx: &ProjectionContext) -> Result<(), Bug> {
        sqlx::query("UPDATE worker_runs SET by = ? WHERE root = ? AND run = ?")
            .bind(&e.by)
            .bind(root_of(ctx))
            .bind(&e.run)
            .execute(pool_of(self.pool.as_ref())?)
            .await
            .map_err(|why| failed("worker-list-write", &why))?;
        self.row(
            ctx,
            vec![("stopping", true.into())],
            Vec::new(),
            Some(("run", e.run.clone().into())),
        )
        .await
    }

    async fn worker_stopped(
        &mut self,
        _: &WorkerStopped,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![("stopped", true.into()), ("due_at", 0.into())],
            Vec::new(),
            None,
        )
        .await
    }

    async fn close_asked(&mut self, _: &CloseAsked, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.row(ctx, vec![("closing", true.into())], Vec::new(), None)
            .await
    }

    async fn worker_closed(
        &mut self,
        _: &WorkerClosed,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.row(
            ctx,
            vec![
                ("closed", true.into()),
                ("closing", false.into()),
                ("due_at", 0.into()),
            ],
            Vec::new(),
            None,
        )
        .await
    }

    async fn stream_deleted(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_ended(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }
}
