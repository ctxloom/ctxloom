//! The distill-run aggregate on angzarr-embedded's markup: a fact in, the
//! change recorded once.

use angzarr_embedded::markup::{
    pack_message, Bug, Context, FactEmit, PageContext, Report, Snapshots,
};
use angzarr_embedded_macros::{aggregate, applies, handles_fact};

use crate::{DistillEvent, DistillHanded, RecordDistillHanded};

#[derive(Clone, Debug, Default)]
pub struct DistillRunAggregate {
    handed: bool,
}

impl DistillRunAggregate {
    /// Whether the launch was handed.
    pub fn handed(&self) -> bool {
        self.handed
    }
}

/// Snapshots the folded flag as its anchor, which holds all of it.
impl Snapshots for DistillRunAggregate {
    type Anchor = crate::generated::DistillRunState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        Some(crate::generated::DistillRunState {
            handed: self.handed,
        })
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.handed = anchor.handed;
        Ok(())
    }
}

#[aggregate(domain = "distill-run", command = crate::DistillRunStateCommand, event = DistillEvent)]
impl DistillRunAggregate {
    /// The launch is about to be made: recorded once, then nothing (a fact is
    /// never refused).
    #[handles_fact(RecordDistillHanded)]
    fn handed_fact(&self, fact: RecordDistillHanded, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = (fact, ctx);
        Ok(FactEmit::of(
            (!self.handed).then(|| pack_message(&DistillHanded {})),
        ))
    }

    #[applies(DistillHanded)]
    fn distill_handed(&mut self, event: DistillHanded, page: &PageContext) {
        let _ = (event, page);
        self.handed = true;
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
