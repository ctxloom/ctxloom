//! The bound on what no one visits: a run enqueued that no runner is ever
//! attached to and no holder leases, and an incarnation owed that no run is
//! ever enqueued for. Their opener died between its steps, and nothing else
//! will end them, so each holds its session running until a restart. The
//! daemon's lease watch bounds them: once the lease time has passed since it
//! first saw one, its end is recorded as a lapse's is, `orphaned`, which
//! reads unproven (no holder reported it). The watch is the liveness the
//! lease watch already keeps: no second timer, no event of its own.

use std::sync::Arc;

use run_launcher::LostRun;
use run_ports::Edge;
use runs_application::{Facts, Recorded};

use crate::daemon::Daemon;
use crate::lease::run_text;
use crate::Open;

/// What an entry of this watch is held by in the liveness: it names no holder
/// a renewal could reach, so only the bound passing ends it.
const UNVISITED: &str = "unvisited:";

/// What the bound found due: the runs owed a runner that no one leases, and the
/// owner-less sessions' incarnations owed with no run.
struct Due {
    runs: Vec<LostRun>,
    incarnations: Vec<(String, u32)>,
}

impl<E: Edge + 'static> Daemon<E> {
    /// End each run owed a runner that holds no lease, and each incarnation of
    /// an owner-less session owed with no run, that has been so for the lease
    /// time since this daemon first saw it. Whether it ended any. The round's
    /// common case, nothing due, costs no await: the ending is an await of its
    /// own, reached only when something is due.
    pub(crate) async fn watch_unvisited(&mut self) -> bool {
        match self.unvisited_due() {
            Some(due) => self.end_unvisited(due).await,
            None => false,
        }
    }

    /// What the liveness finds past the bound among what no one visits; none
    /// when nothing is due or no liveness is kept.
    fn unvisited_due(&self) -> Option<Due> {
        let liveness = self.liveness.as_ref()?;
        let leased: std::collections::BTreeSet<(String, u32)> = self
            .launches
            .projector()
            .pending()
            .leases()
            .into_iter()
            .map(|lease| (lease.session, lease.incarnation))
            .collect();
        let owed: Vec<_> = self
            .launches_now()
            .0
            .into_iter()
            .filter(|launch| !leased.contains(&(launch.session.clone(), launch.incarnation)))
            .collect();
        let visits: Vec<(String, u32)> = self.board.projector().board().unvisited();
        let open: Vec<Open> = owed
            .iter()
            .map(|launch| (launch.session.as_str(), launch.incarnation))
            .chain(visits.iter().map(|(session, n)| (session.as_str(), *n)))
            .map(|(session, incarnation)| Open {
                run: run_text(session, incarnation),
                holder: UNVISITED.to_string(),
                ttl_seconds: self.lease_seconds,
            })
            .collect();
        let lapsed = liveness.lapsed_within(UNVISITED, &open);
        if lapsed.is_empty() {
            return None;
        }
        let due = |session: &str, incarnation: u32| {
            lapsed
                .iter()
                .any(|(run, _)| *run == run_text(session, incarnation))
        };
        Some(Due {
            runs: owed
                .iter()
                .filter(|launch| due(&launch.session, launch.incarnation))
                .map(LostRun::owed)
                .collect(),
            incarnations: visits
                .into_iter()
                .filter(|(session, n)| due(session, *n))
                .collect(),
        })
    }

    /// Record the ends `due` names: each run through the reaper the start-up
    /// sweep uses, each incarnation by its keyed end. Whether any was ended
    /// by this call: a run skipped (ended and released) counts as work done,
    /// as in `follow_up_lapsed`; a duplicate end, or none reaped, does not.
    async fn end_unvisited(&mut self, due: Due) -> bool {
        let mut ended = false;
        if !due.runs.is_empty() {
            match self.reaped(&due.runs).await {
                Ok(reaped) => {
                    ended |= !(reaped.swept.is_empty() && reaped.skipped.is_empty());
                }
                Err(why) => (self.say)(&format!("an unvisited run was not ended: {why}")),
            }
        }
        let facts = Facts::new(Arc::clone(&self.edge));
        for (session, incarnation) in &due.incarnations {
            match facts
                .incarnation_ended(session, *incarnation, sessions::CAUSE_ORPHANED)
                .await
            {
                Ok(recorded) => ended |= recorded == Recorded::Applied,
                Err(error) => (self.say)(&format!(
                    "{session}: its unvisited incarnation was not ended: {error:?}"
                )),
            }
        }
        ended
    }
}

#[cfg(test)]
#[path = "unvisited.test.rs"]
mod tests;
