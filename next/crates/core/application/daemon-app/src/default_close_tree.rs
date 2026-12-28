//! DefaultCloseTree: a worker that is closed gives its worktree back, but only if everything in it is committed; otherwise the
//! folder stays where it is and the branch always does. Asked again, it changes nothing: the tree's port answers that it is
//! already gone, or keeps it again.

use tree_ports::WorkerSite;
use worker::domain::WorkerClosed;

use crate::domain::*;
use crate::facts::WorkerFacts;
use crate::shop::{cover_of, events};
use crate::work::Work;

#[derive(Clone, Default)]
pub struct DefaultCloseTree {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<CloseTreeSends> {
    Outputs::new()
}

impl DefaultCloseTree {
    fn work(&self) -> Result<&Work, Bug> {
        self.work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))
    }
}

/// The site of a worker's tree, for the port that makes and takes back trees.
pub fn site_of(work: &Work, worker: &str) -> WorkerSite {
    let trees_dir = work.outside.layout.trees_dir();
    WorkerSite {
        worker: worker.to_owned(),
        orchestrator_dir: trees_dir.clone(),
        trees_dir,
    }
}

impl CloseTree for DefaultCloseTree {
    async fn worker_closed_verdict(
        &self,
        event: &WorkerClosed,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<CloseTreeSends>>, Bug> {
        // A worker with no tree of its own has nothing to give back.
        let made = matches!(
            event.worktree.record,
            worker::domain::WorktreeRecord::Made(_)
        );
        Ok(match made {
            true => Verdict::Deliver,
            false => Verdict::Skip(nothing()),
        })
    }

    async fn worker_closed(
        &self,
        _: &WorkerClosed,
        ctx: &ReactorContext,
    ) -> Result<Outputs<CloseTreeSends>, Bug> {
        let work = self.work()?;
        let shop = work.handle.need()?;
        let facts = WorkerFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
        let site = site_of(work, &facts.name);
        // git is slow and blocking: a task does it, and the answer is asked for when it is wanted (`close` again).
        let work = work.clone();
        tokio::spawn(async move {
            if let Err(why) = work.end_tree(site).await {
                work.log("a closed worker's worktree could not be given back", why);
            }
        });
        Ok(nothing())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<CloseTreeSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<CloseTreeSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
