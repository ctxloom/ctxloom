//! DefaultRunnerProcesses: the row of the page that is built. A run that has ended has its key taken back; a run whose runner did not
//! come in its time has no process of the daemon's to end (a one-off request's runner is the person's own command), so its end is recorded
//! as one that could not start. Starting and ending processes is for children, and grows then. Asked twice, it does nothing the second time:
//! a key that is gone is gone, and the session records the end of a run once.

use session::domain::RunnerEndWhy;
use session::domain::{RecordRunEnded, RunEnded, RunnerEndWanted, SessionEnded, SessionRoot};
use words_v2::domain::Ending;

use angzarr_embedded::markup::AggregateRoot as _;

use crate::domain::*;
use crate::keys::RunKeys;

#[derive(Clone, Debug, Default)]
pub struct DefaultRunnerProcesses {
    pub keys: Option<RunKeys>,
}

/// The fact that a run whose runner never came is over, at `when`.
pub fn never_came(run: &str, when: angzarr_embedded::Timestamp) -> RecordRunEnded {
    RecordRunEnded {
        run: run.to_owned(),
        how: Ending::CouldNotStart,
        code: 0,
        signal: 0,
        goes_on_as: String::new(),
        store_damaged: false,
        unreadable: String::new(),
        limit_until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        differs: vec![],
        unanswered: vec![],
        cut_on_purpose: false,
        turn_completed: false,
        turn_cut: false,
        when,
    }
}

impl RunnerProcesses for DefaultRunnerProcesses {
    async fn run_ended_verdict(
        &self,
        _: &RunEnded,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn run_ended(
        &self,
        event: &RunEnded,
        _: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        let keys = self
            .keys
            .as_ref()
            .ok_or_else(|| Bug::new("session-app-without-keys"))?;
        keys.take_back(&event.run);
        Ok(Outputs::new())
    }

    async fn session_ended_verdict(
        &self,
        _: &SessionEnded,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    /// A session that ended with no run (its start was refused) has a key that no run's end takes back.
    async fn session_ended(
        &self,
        event: &SessionEnded,
        _: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        self.keys
            .as_ref()
            .ok_or_else(|| Bug::new("session-app-without-keys"))?
            .take_back_session(&event.session);
        Ok(Outputs::new())
    }

    async fn runner_end_wanted_verdict(
        &self,
        _: &RunnerEndWanted,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn runner_end_wanted(
        &self,
        event: &RunnerEndWanted,
        ctx: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        Ok(match event.why {
            RunnerEndWhy::DidNotStart => Outputs::new().send_to(
                SessionRoot::of(ctx.source_root().clone()),
                never_came(&event.run, ctx.recorded_at()),
            ),
            // [inferred] A runner that lives and does not stop, or does not settle, is a process to end: for children, not built yet.
            _ => Outputs::new(),
        })
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }
}
