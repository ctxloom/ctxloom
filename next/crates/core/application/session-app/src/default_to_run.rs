//! DefaultToRun: a start that was made is the command that begins its run. The policy sees the event alone, which names the run.

use run_v2::domain::{BeginRun, RunRoot, TookOver};
use session::domain::StartMade;

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultToRun;

/// The command that the start makes: the whole launch, and no run that it takes over from.
pub fn begin(event: &StartMade) -> (RunRoot, BeginRun) {
    (
        RunRoot::of(crate::run_root(&event.launch.run)),
        BeginRun {
            launch: event.launch.clone(),
            took_over: TookOver::default(),
        },
    )
}

impl ToRun for DefaultToRun {
    fn start_made(&self, event: &StartMade, _: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        let (root, command) = begin(event);
        Ok(Outputs::new().send_to(root, command))
    }

    /// A run that has begun, or is over, refuses the command; nothing follows: the session has what it needs from what the run tells.
    fn refused(&self, _: ToRunCommand, _: ToRunRefusal, _: &Refused) -> Result<(), Bug> {
        Ok(())
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(Outputs::new())
    }
}
