//! The distill-run aggregate on angzarr-embedded's markup: a fact in, the
//! change recorded once.

use angzarr_embedded::markup::{Context, PageContext, Report};

use crate::{Bug, DistillHanded, RecordDistillHanded, RecordDistillHandedEmits};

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

impl crate::domain::DistillRun for DistillRunAggregate {
    /// The launch is about to be made: recorded once, then nothing (a fact is
    /// never refused).
    fn record_distill_handed(
        &self,
        _fact: &RecordDistillHanded,
        _ctx: &Context,
    ) -> Result<RecordDistillHandedEmits, Bug> {
        Ok((!self.handed)
            .then_some(DistillHanded {})
            .map_or_else(RecordDistillHandedEmits::none, Into::into))
    }

    fn apply_distill_handed(state: &mut Self, _event: &DistillHanded, _page: &PageContext<'_>) {
        state.handed = true;
    }

    /// Snapshots the folded flag as its anchor, which holds all of it.
    fn snapshot(&self) -> Option<crate::state_layer::DistillRunState> {
        Some(crate::state_layer::DistillRunState {
            handed: self.handed,
        })
    }

    fn restore(&mut self, anchor: crate::state_layer::DistillRunState) -> Result<(), Report> {
        self.handed = anchor.handed;
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
