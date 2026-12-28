//! Closing a worker with the workers that depend on it: a worker with open children is refused and they are named, or, when asked, they
//! are closed first, the deepest first. A child that is being started while a close runs cannot slip through: starting a child holds
//! the orchestrator's family gate for reading, a close holds it for writing, so one of the two comes first and the other sees it
//! (a close that came first leaves an orchestrator that is closing, and the child is refused; a start that came first has its child
//! in the list, which the close then closes).
//!
//! The gate is a lock in the daemon's memory, and that is allowed because it holds no work and passes none: it only orders two
//! commands that one process, the one writer of the store, takes at once. What a close decides is on record, worker by worker, in the
//! workers' own events (a worker that is closing or closed refuses a new child by what its stream says, never by what the gate says).
//! A daemon that dies in the middle of a close with children loses the gate and nothing else: the workers closed so far stay closed,
//! the rest are open, and the next daemon begins with a gate that is free. The command given again lists the children that are still
//! open and closes them, then the worker; each close is made under the call's own id, so what was done is not done twice.

use angzarr_embedded::Answer;
use futures::future::BoxFuture;
use futures::FutureExt as _;
use worker::domain::{Caller, CloseWorkerRefuses, Origin, WorkerClient};

use worker_ports::{At, Moment};

use crate::core::{command_id, Core};
use crate::shop::{root, LIMIT};
use crate::work::stamp;

/// Reached when a child has been closed and its orchestrator, or the rest of its family, has not: a test kills the daemon here.
pub const CHILD_CLOSED: Moment = Moment::new("close-child-closed");

/// Reached when the close of a mother has found that the run of a child still lives, and waits for it: a test holds it there.
pub const CHILD_RUN_WAITED: Moment = Moment::new("close-waits-for-child");

/// How long the end of a run that is already on its way is given after the time of its stop, in real time `[inferred]`.
const END_ON_ITS_WAY: std::time::Duration = std::time::Duration::from_secs(3);

/// What a close kept of a worker's worktree: where, and the small ignored files that are the reason (none when it is unsaved work).
#[derive(Default)]
pub struct Kept {
    pub folder: Option<std::path::PathBuf>,
    pub ignored: Vec<String>,
    /// The folder could not be taken back, and why.
    pub not_removed: Option<worker_ports::NotRemoved>,
}

/// Why a worker was not closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unclosable {
    NoSuchWorker(String),
    IsClosed(String),
    NotYourChild(String),
    /// The worker has children that are not closed, and was not asked to close them.
    OpenChildren {
        worker: String,
        children: Vec<String>,
    },
    Unavailable(String),
}

fn at_of(moment: angzarr_embedded::Timestamp) -> At {
    At::from_unix(std::time::Duration::from_secs(
        u64::try_from(moment.as_second()).unwrap_or(0),
    ))
}

fn unavailable(why: impl ToString) -> Unclosable {
    Unclosable::Unavailable(why.to_string())
}

impl Core {
    /// The children of a worker that are neither closed nor on their way to it, in the order they were opened.
    pub async fn open_children(&self, worker: &str) -> Result<Vec<String>, Unclosable> {
        let rows = worker_list::list(&self.pool).await.map_err(unavailable)?;
        Ok(rows
            .into_iter()
            .filter(|r| {
                r.child && !r.one_off && r.orchestrator == worker && !r.closed && !r.closing
            })
            .map(|r| r.name)
            .collect())
    }

    /// Closes the worker, and with `with_children` the workers under it first, each worker's own children before it. Nothing is closed
    /// unless the worker itself may be: a refusal of the worker comes before any child is touched. The answer is the workers closed, in the
    /// order they were closed: the deepest first, the worker last. Asked again under the same call it closes nothing twice.
    pub async fn close_family(
        &self,
        worker: &str,
        caller: Caller,
        call: &str,
        with_children: bool,
    ) -> Result<Vec<String>, Unclosable> {
        self.close_family_of(worker, caller, call, with_children, worker)
            .await?;
        self.family_of_call(call, worker).await
    }

    /// The workers that the call closed under `root`, the deepest first, as the workers' own closes say it: each close carries its call and
    /// the worker the call closes. Read from the events, so a repeat of the call names all of them, also those that an earlier try closed
    /// before its connection was lost or its daemon was killed.
    async fn family_of_call(&self, call: &str, root: &str) -> Result<Vec<String>, Unclosable> {
        let rows = worker_list::list(&self.pool).await.map_err(unavailable)?;
        let mut order = Vec::new();
        let mut visit: Vec<(String, bool)> = vec![(root.to_owned(), false)];
        // Post-order: a worker's children, in the order they were opened, then the worker.
        while let Some((worker, seen)) = visit.pop() {
            if seen {
                let facts = self.facts(&worker).await.map_err(unavailable)?;
                if facts
                    .closed_under
                    .is_some_and(|(by, family)| by == call && family == root)
                {
                    order.push(worker);
                }
                continue;
            }
            visit.push((worker.clone(), true));
            let children = rows
                .iter()
                .filter(|r| r.child && !r.one_off && r.orchestrator == worker)
                .map(|r| r.name.clone());
            for child in children.collect::<Vec<_>>().into_iter().rev() {
                visit.push((child, false));
            }
        }
        Ok(order)
    }

    fn close_family_of<'a>(
        &'a self,
        worker: &'a str,
        caller: Caller,
        call: &'a str,
        with_children: bool,
        family: &'a str,
    ) -> BoxFuture<'a, Result<Vec<String>, Unclosable>> {
        async move {
            let gate = self.work.family(worker);
            let _held = gate.write().await;
            let facts = self.facts(worker).await.map_err(unavailable)?;
            if !facts.opened {
                return Err(Unclosable::NoSuchWorker(worker.to_owned()));
            }
            let children = self.open_children(worker).await?;
            let mut order = Vec::new();
            if !children.is_empty() {
                // A worker with children is the caller's to close before the children are named or touched. Whether a worker that has
                // none is closed already, is unknown, or was closed by this very call, is the worker's own to answer.
                if caller.origin == Origin::Agent
                    && (caller.worker.is_empty() || caller.worker != facts.orchestrator)
                {
                    return Err(Unclosable::NotYourChild(worker.to_owned()));
                }
                if !with_children {
                    return Err(Unclosable::OpenChildren {
                        worker: worker.to_owned(),
                        children,
                    });
                }
                let mother = Caller {
                    origin: Origin::Agent,
                    worker: worker.to_owned(),
                };
                for child in &children {
                    match self
                        .close_family_of(child, mother.clone(), call, true, family)
                        .await
                    {
                        Ok(mut done) => {
                            order.append(&mut done);
                            self.work.outside.moments.reached(CHILD_CLOSED);
                        }
                        // Closed in the meantime by someone else: nothing is left to close of it.
                        Err(Unclosable::IsClosed(_) | Unclosable::NoSuchWorker(_)) => {}
                        Err(other) => return Err(other),
                    }
                }
            }
            // The children are asked to close, not waited for: the mother goes after the run of each has ended, or she stays open.
            if !children.is_empty() {
                self.await_children_over(worker, &children).await?;
            }
            let shop = self
                .shop()
                .ok_or_else(|| unavailable("the daemon has not started"))?;
            let now = self.work.outside.clock.now();
            let by = stamp(now.checked_add(self.work.stop_wait()).unwrap_or(now));
            let answer = WorkerClient::new(shop)
                .close_worker(root(worker))
                .caller(caller)
                .stop_by(by)
                .call(call)
                .family(family)
                .send(command_id(call, &format!("close/{worker}")), LIMIT)
                .await
                .map_err(unavailable)?;
            match answer {
                Answer::Accepted(accepted) => {
                    // A close of a worker whose run lives asks the run to stop: the run is asked by the daemon itself and has taken the
                    // stop before the close goes on, so that nothing after it (a turn that ends, a message that waits) overtakes it.
                    let wished =
                        accepted
                            .events()
                            .map_err(unavailable)?
                            .iter()
                            .find_map(|e| match e {
                                worker::domain::WorkerEvent::StopWished(s) => Some(s.run.clone()),
                                _ => None,
                            });
                    if let Some(run) = wished {
                        self.stop_taken(call, &run).await;
                    }
                }
                Answer::Refused(CloseWorkerRefuses::NoSuchWorker(_)) => {
                    return Err(Unclosable::NoSuchWorker(worker.to_owned()))
                }
                Answer::Refused(CloseWorkerRefuses::IsClosed(_)) => {
                    return Err(Unclosable::IsClosed(worker.to_owned()))
                }
                Answer::Refused(CloseWorkerRefuses::NotYourChild(_)) => {
                    return Err(Unclosable::NotYourChild(worker.to_owned()))
                }
            }
            order.push(worker.to_owned());
            Ok(order)
        }
        .boxed()
    }

    /// Waits until no run of a child of `worker` lives: the children that were just closed, and those that were closing before. The wait
    /// is bounded by the stop's own force: when its time is over on ctxloom's clock, the end that is on its way is given a moment of
    /// real time, and a run that still lives then keeps the mother open, and the answer names the child `[inferred]`.
    async fn await_children_over(
        &self,
        worker: &str,
        closed_now: &[String],
    ) -> Result<(), Unclosable> {
        let mut children: Vec<String> = closed_now.to_vec();
        let rows = worker_list::list(&self.pool).await.map_err(unavailable)?;
        for row in rows {
            if row.child
                && !row.one_off
                && row.orchestrator == worker
                && !children.contains(&row.name)
            {
                children.push(row.name);
            }
        }
        for child in children {
            if !self.run_over(&child).await.map_err(unavailable)? {
                return Err(unavailable(format!(
                    "{worker} is not closed: the run of its child {child} still lives; the child is closing, and {worker} can be closed when its run has ended"
                )));
            }
        }
        Ok(())
    }
}

impl Core {
    /// Waits until no run of `worker` lives, bounded by the stop's own force: when its time is over on ctxloom's clock, the end that is on
    /// its way is given a moment of real time. True when the run is over; false when it still lives then.
    pub async fn run_over(&self, worker: &str) -> Result<bool, crate::shop::Unreadable> {
        let mut ends = self.work.ends();
        let mut waited = false;
        loop {
            let facts = self.facts(worker).await?;
            if facts.live().is_none() {
                return Ok(true);
            }
            if !waited {
                waited = true;
                self.work.outside.moments.reached(CHILD_RUN_WAITED);
            }
            let over = match facts.stop_by.map(at_of) {
                Some(at) => {
                    let clock = self.work.outside.clock.clone();
                    tokio::select! {
                        changed = ends.changed() => { if changed.is_err() { true } else { continue } },
                        () = clock.sleep_until(at) => true,
                    }
                }
                None => true,
            };
            if !over {
                continue;
            }
            // The time is over: an end that is on its way is given a moment of real time to be there.
            let until = tokio::time::Instant::now() + END_ON_ITS_WAY;
            loop {
                if self.facts(worker).await?.live().is_none() {
                    return Ok(true);
                }
                if !matches!(
                    tokio::time::timeout_at(until, ends.changed()).await,
                    Ok(Ok(()))
                ) {
                    return Ok(false);
                }
            }
        }
    }

    /// What became of the worktree of a closed worker (`facts` are its own): given back by the reactor, and asked again here it says what
    /// became of it, the first answer standing.
    pub async fn kept_tree(&self, worker: &str, facts: &crate::facts::WorkerFacts) -> Kept {
        use worker::domain::TreeEnd;
        use worker_ports::NotRemoved;
        if !matches!(
            facts.worktree.as_ref().map(|w| &w.record),
            Some(worker::domain::WorktreeRecord::Made(_))
        ) {
            return Kept::default();
        }
        let site = crate::default_close_tree::site_of(&self.work, worker);
        // The answer is the record's: git is asked only while there is none, and then once.
        let Ok(record) = self.work.end_tree(site).await else {
            return Kept::default();
        };
        let folder = std::path::PathBuf::from(&record.folder);
        match record.end {
            TreeEnd::Removed | TreeEnd::AlreadyGone => Kept::default(),
            TreeEnd::Kept if !record.why.is_empty() => Kept {
                not_removed: Some(NotRemoved {
                    folder: folder.clone(),
                    why: record.why,
                }),
                folder: Some(folder),
                ignored: Vec::new(),
            },
            TreeEnd::Kept => Kept {
                folder: Some(folder),
                ignored: record.ignored,
                not_removed: None,
            },
            // The close itself failed (git, a lock, no right): the worker is closed, and the folder may still be there.
            TreeEnd::Failed => Kept {
                not_removed: Some(NotRemoved {
                    folder,
                    why: record.why,
                }),
                ..Kept::default()
            },
        }
    }
}
