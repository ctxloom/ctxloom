//! What the work of the outside world lost with a daemon that was killed after it had handled an event and before the work was
//! done: at every start, before the runner's door serves, each thing is looked for again and done again. Each is safe to repeat.

use std::time::Duration;

use angzarr_store_sqlite::sqlx::SqlitePool;
use worker::domain::WorktreeRecord;
use worker_ports::At;

use crate::default_close_tree::site_of;
use crate::default_end_by_force::end;
use crate::work::{worker_of, Work};

fn at_of(moment: angzarr_embedded::Timestamp) -> At {
    At::from_unix(Duration::from_secs(
        u64::try_from(moment.as_second()).unwrap_or(0),
    ))
}

/// Looks at every worker that has a run that lives, and every folder of the trees directory, and does again what a kill may have
/// lost: a stop that is overdue ends its runner by force (by the clock of ctxloom, or because the record says it was found
/// overdue); a child's runner that this process did not start, that never reported itself and whose lock is free is gone; a
/// folder of a worker that is closed is given back (it answers the same when repeated).
pub async fn recover(work: &Work, pool: &SqlitePool) {
    let now = work.outside.clock.now();
    let rows = match worker_list::list(pool).await {
        Ok(rows) => rows,
        Err(why) => {
            work.log("the workers could not be read at the start", why);
            return;
        }
    };
    for row in rows.iter().filter(|row| row.live) {
        let facts = match work.facts(&row.name).await {
            Ok(facts) => facts,
            Err(why) => {
                work.log("a worker could not be read at the start", why);
                continue;
            }
        };
        let run = row.run.clone();
        let due = facts.stop_by.is_some_and(|by| at_of(by) <= now) || facts.overdue.contains(&run);
        if due && facts.live() == Some(run.as_str()) {
            // The stop is on record as overdue before the run is ended, whether or not its alarm has come: the alarm of a run that is
            // over says nothing.
            if let (false, Some(by)) = (facts.overdue.contains(&run), facts.stop_by) {
                if let Err(why) = work.stop_is_overdue(&row.name, &run, by).await {
                    work.log("an overdue stop could not be put on record", why);
                }
            }
            end(work.clone(), run, facts.connected.get(&row.run).copied());
            continue;
        }
        let free = !work
            .outside
            .locks
            .is_held(&Work::name(worker_of(&run)))
            .unwrap_or(true);
        if facts.child && !facts.was_connected(&run) && !work.started_here(&run) {
            if free {
                work.runner_gone(&run).await;
            } else if work.first_start(&run) {
                // The lock is held by a runner that is not this run's own (the run was wished while the one before had a moment more to end,
                // and the daemon died while the wish waited for it): the wait is made again, and the run is started when the lock is free.
                crate::default_start_runner::DefaultStartRunner::default()
                    .start_when_free(work, &run);
            }
        }
    }
    for name in work.outside.layout.tree_folders() {
        match work.facts(&name).await {
            Ok(facts)
                if facts.closed
                    && facts.tree_ended.is_none()
                    && matches!(
                        facts.worktree.as_ref().map(|w| &w.record),
                        Some(WorktreeRecord::Made(_))
                    ) =>
            {
                if let Err(why) = work.end_tree(site_of(work, &name)).await {
                    work.log("a closed worker's worktree could not be given back", why);
                }
            }
            Ok(_) => {}
            Err(why) => work.log("a folder of the trees could not be judged", why),
        }
    }
}
