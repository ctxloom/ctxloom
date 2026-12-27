//! DefaultStopToRun: a stop that the seat wished is asked of the run, in a policy of its own so that it is never behind a message
//! that cannot be delivered. A run that has ended is no error: the stop succeeds, and says there was nothing to stop.

use run::domain::{RunRoot, StopRun};

use crate::domain::*;
use crate::work::run_uuid;

#[derive(Clone, Debug, Default)]
pub struct DefaultStopToRun;

impl StopToRun for DefaultStopToRun {
    fn stop_wished(
        &self,
        event: &::seat::domain::StopWished,
        _: &PolicyContext,
    ) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(Outputs::new().send_to(RunRoot::of(run_uuid(&event.run)), StopRun {}))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(Outputs::new())
    }
}
