//! DefaultStopToRun: a stop or an end that the session asked for a run that lives is asked of that run. A stop with no run (none
//! lived) has nothing to stop.

use run_v2::domain::{RunRoot, StopRun};
use session::domain::{EndAsked, StopAsked};

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultStopToRun;

/// The stop of the run `name`, if there is one.
pub fn stop(name: &str) -> Outputs<StopToRunSends> {
    if name.is_empty() {
        return Outputs::new();
    }
    Outputs::new().send_to(RunRoot::of(crate::run_root(name)), StopRun {})
}

impl StopToRun for DefaultStopToRun {
    fn stop_asked(
        &self,
        event: &StopAsked,
        _: &PolicyContext,
    ) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(stop(&event.run))
    }

    fn end_asked(
        &self,
        event: &EndAsked,
        _: &PolicyContext,
    ) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(stop(&event.run))
    }

    /// A run that has begun, or is over, refuses the command; nothing follows: the session has what it needs from what the run tells.
    fn refused(&self, _: StopToRunCommand, _: StopToRunRefusal, _: &Refused) -> Result<(), Bug> {
        Ok(())
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Result<Outputs<StopToRunSends>, Bug> {
        Ok(Outputs::new())
    }
}
