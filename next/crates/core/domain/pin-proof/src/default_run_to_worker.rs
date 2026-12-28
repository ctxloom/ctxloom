//! DefaultRunToSeat: what the run posted is told to its seat, in another process, as a fact.

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultRunToSeat;

impl RunToSeat for DefaultRunToSeat {
    fn posted(&self, event: &Posted, ctx: &PolicyContext) -> Result<Outputs<RunToSeatSends>, Bug> {
        let seat = SeatRoot::of(ctx.source_root().clone());
        Ok(Outputs::new().send_to(
            seat,
            RecordHeard {
                text: event.text.clone(),
            },
        ))
    }

    fn stream_deleted(&self, _ctx: &PolicyContext) -> Result<Outputs<RunToSeatSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _ctx: &PolicyContext) -> Result<Outputs<RunToSeatSends>, Bug> {
        Ok(Outputs::new())
    }
}
