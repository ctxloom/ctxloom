//! DefaultCloseTree: a seat that is closed gives its worktree back, but only if everything in it is committed; otherwise the
//! folder stays where it is and the branch always does. Asked again, it changes nothing: the tree's port answers that it is
//! already gone, or keeps it again.

use seat::domain::SeatClosed;
use tree_ports::SeatSite;

use crate::domain::*;
use crate::facts::SeatFacts;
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

/// The site of a seat's tree, for the port that makes and takes back trees.
pub fn site_of(work: &Work, seat: &str) -> SeatSite {
    let trees_dir = work.outside.layout.trees_dir();
    SeatSite {
        seat: seat.to_owned(),
        orchestrator_dir: trees_dir.clone(),
        trees_dir,
    }
}

impl CloseTree for DefaultCloseTree {
    async fn seat_closed_verdict(
        &self,
        event: &SeatClosed,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<CloseTreeSends>>, Bug> {
        // A seat with no tree of its own has nothing to give back.
        let made = matches!(event.worktree.record, seat::domain::WorktreeRecord::Made(_));
        Ok(match made {
            true => Verdict::Deliver,
            false => Verdict::Skip(nothing()),
        })
    }

    async fn seat_closed(
        &self,
        _: &SeatClosed,
        ctx: &ReactorContext,
    ) -> Result<Outputs<CloseTreeSends>, Bug> {
        let work = self.work()?;
        let shop = work.handle.need()?;
        let facts = SeatFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
        let site = site_of(work, &facts.name);
        // git is slow and blocking: a task does it, and the answer is asked for when it is wanted (`close` again).
        let work = work.clone();
        tokio::spawn(async move {
            if let Err(why) = work.close_tree(site).await {
                work.log("a closed seat's worktree could not be given back", why);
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
