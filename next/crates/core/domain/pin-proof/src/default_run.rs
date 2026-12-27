//! DefaultRun: a run records what is posted, and what was handed over.

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultRun;

impl Run for DefaultRun {
    fn post(&self, cmd: &Post, _ctx: &Context) -> Result<PostEmits<Self>, Failed<Unrefusable>> {
        Ok(Posted {
            text: cmd.text.clone(),
        }
        .into())
    }

    fn record_handed_over(
        &self,
        fact: &RecordHandedOver,
        _ctx: &Context,
    ) -> Result<RecordHandedOverEmits, Bug> {
        Ok(HandedOver {
            text: fact.text.clone(),
        }
        .into())
    }

    fn apply_posted(_state: &mut Self, _event: &Posted, _page: &PageContext<'_>) {}

    fn apply_handed_over(_state: &mut Self, _event: &HandedOver, _page: &PageContext<'_>) {}
}
