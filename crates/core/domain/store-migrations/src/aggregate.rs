//! The store-migration aggregate on angzarr-embedded's markup: a fact in, the
//! change recorded once.

use angzarr_embedded::markup::{
    pack_message, Bug, Context, FactEmit, PageContext, Report, Snapshots,
};
use angzarr_embedded_macros::{aggregate, applies, handles_fact};

use crate::{MigrationApplied, MigrationEvent, RecordMigrationApplied};

#[derive(Clone, Debug, Default)]
pub struct StoreMigrationAggregate {
    applied: bool,
}

impl StoreMigrationAggregate {
    /// Whether the migration was applied.
    pub fn applied(&self) -> bool {
        self.applied
    }
}

/// Snapshots the folded flag as its anchor, which holds all of it.
impl Snapshots for StoreMigrationAggregate {
    type Anchor = crate::generated::StoreMigrationState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        Some(crate::generated::StoreMigrationState {
            applied: self.applied,
        })
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.applied = anchor.applied;
        Ok(())
    }
}

#[aggregate(domain = "store-migration", command = crate::StoreMigrationStateCommand, event = MigrationEvent)]
impl StoreMigrationAggregate {
    /// The migration was applied: recorded once, then nothing (a fact is
    /// never refused).
    #[handles_fact(RecordMigrationApplied)]
    fn applied_fact(
        &self,
        fact: RecordMigrationApplied,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        Ok(FactEmit::of((!self.applied).then(|| {
            pack_message(&MigrationApplied { name: fact.name })
        })))
    }

    #[applies(MigrationApplied)]
    fn migration_applied(&mut self, event: MigrationApplied, page: &PageContext) {
        let _ = (event, page);
        self.applied = true;
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
