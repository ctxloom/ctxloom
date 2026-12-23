//! The re-host (T19, S18, S47; owner s4-Q9): a child whose host was lost (a
//! killed daemon's, ended `orphaned` once its lease lapses) is owed its
//! next incarnation, cause `rehost` (or, handed over by a draining daemon,
//! cause `drain`, s4-Q5: never counted, never given up for the budget), and
//! started again by the plan's start step, resuming its own conversation in its own session home, its
//! settings written again from the user's config (T21).
//!
//! The budget is the session's to decide (S47: decide reads no clock): it
//! folds its own `IncarnationOwed{reason: rehost}` by their recorded
//! instants and counts the hour before the loss the re-host answers. Past
//! [`sessions::REHOST_BUDGET`] the session gives the child up
//! (`RehostGivenUp`): it stays ended, runner-lost, the plan makes it no
//! re-host again, and a policy tells its owner,
//! `notice:<child>:<n>:rehost-budget`.

use angzarr_embedded::Failure;
use run_ports::Edge;
use session_policies::{session_cover, Keyed, RunAt};
use sessions::RehostSession;

use crate::daemon::{Daemon, Taken};

impl<E: Edge + 'static> Daemon<E> {
    /// The re-host of the lost child `at` names (its next incarnation):
    /// `RehostSession`, keyed by the incarnation it owes. Decided by the
    /// session (owed, or given up for the budget), the step is done; refused
    /// (someone else resumed it, it closed), the step is refused.
    pub(crate) async fn rehost(
        &mut self,
        project_id: &str,
        at: &RunAt,
        harp: &str,
        cause: &str,
    ) -> Taken {
        let Some(cover) = session_cover(&at.session) else {
            return Taken::Done;
        };
        let key = format!("rehost:{}:{}", at.session, at.incarnation);
        let rehost = Keyed {
            project_id: project_id.to_string(),
            cover,
            key: key.clone(),
            command: RehostSession {
                cause: cause.to_string(),
                runtime: String::new(),
                give_up_after_seconds: None,
            },
        };
        match self.edge.handle(rehost.book()).await {
            Ok(_) => {
                (self.say)(&format!(
                    "{harp}: re-host decided for incarnation {}",
                    at.incarnation
                ));
                Taken::Done
            }
            Err(Failure::Rejected(rejected)) => {
                (self.say)(&format!("{key} refused: {}", rejected.report()));
                Taken::Refused
            }
            Err(other) => {
                if self.complained.insert(key.clone()) {
                    (self.say)(&format!("{key} failed: {other:?}"));
                }
                Taken::Again
            }
        }
    }
}
