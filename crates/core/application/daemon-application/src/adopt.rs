//! A daemon dying under a live TUI (owner, 2026-11-14; U5 found that U6's
//! sweep does not cover it): the daemon that prepared an interactive session
//! ([`crate::Terminals`]) would have ended its incarnation and let its
//! checkout go once its frontend reported the TUI's exit; killed, nobody
//! would. So a new daemon ADOPTS, at its start ([`Daemon::start_up`]), every
//! run its sweep leaves (a run owed a runner or started, whose owner its
//! lease says is alive: a live frontend's, given a grace at the start), and
//! takes over its END PATH, as the original daemon's would have run it:
//!
//! - the frontend's exit report (its `RecordRunExited`, or its `RecordLaunchFailed`)
//!   ends the run: its incarnation is ended (`runner-exit`, or
//!   `launch-failed` for one never started) and its checkout let go
//!   WIP-safe (a clean one removed, one holding work left and said; never
//!   forced, never a prune);
//! - a frontend gone without reporting stops renewing its lease, and the
//!   scheduler's alarm ends the run (runner loss, or orphaned when it never
//!   started): what follows that end (its incarnation ended `orphaned`, its
//!   checkout let go) is [`Daemon::follow_up_lapsed`]'s, for every run.
//!
//! Adoption is the start's only: a run a later daemon round sees is this
//! daemon's own or already adopted. A draining daemon hands over its
//! children and leaves its TUIs untouched; the daemon after it adopts them
//! at its start, so the two never act on one run.

use std::sync::Arc;

use angzarr_embedded::v1::{event_page, EventPage, Uuid};
use angzarr_embedded::{Catalog, Payload, Processed, ReadStore, Store};
use pending_launches::{PendingLaunch, StartedRun};
use run_ports::Edge;
use runs_application::Facts;

use crate::daemon::Daemon;
use run_launcher::{Released, Swept};

/// Why an adopted run's incarnation ended: its engine ran and exited, or it
/// never started.
const RUNNER_EXIT: &str = "runner-exit";
const LAUNCH_FAILED: &str = "launch-failed";

/// A run this daemon adopted: where its owner's locks are, as the store
/// said them at its start (its session's place is its mint's, for a run owed
/// a runner as for one started, so one started and ended before it was ever
/// listed started still lets its checkout go in its project).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Adopted {
    pub(crate) run: Uuid,
    pub(crate) session: String,
    pub(crate) incarnation: u32,
    pub(crate) project_dir: String,
    pub(crate) harp: String,
}

/// The run's stream, as far as its end path reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Read {
    /// Its `RecordRunnerStarted`'s workspace, once started.
    started: Option<String>,
    /// Its end's cause, once ended.
    ended: Option<runs::EndCause>,
}

fn text(root: &Uuid) -> String {
    uuid::Uuid::from_slice(&root.value)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

fn read(pages: &[EventPage]) -> Read {
    let mut read = Read::default();
    for page in pages {
        let Some(event_page::Body::Event(any)) = &page.body else {
            continue;
        };
        match runs::RunEvent::from_any(any) {
            Ok(runs::RunEvent::RunnerStartedRecorded(started)) => {
                read.started = Some(started.workspace);
            }
            Ok(runs::RunEvent::RunEnded(ended)) => read.ended = Some(ended.cause),
            _ => {}
        }
    }
    read
}

impl<E: Edge + 'static> Daemon<E> {
    /// Adopt every run the start's sweep left (`owed`, `started`): their
    /// owner is alive, or not proven gone, and none is this daemon's.
    pub(crate) fn adopt(&mut self, owed: &[PendingLaunch], started: &[StartedRun]) {
        for launch in owed {
            self.adopt_one(Adopted {
                run: launch.run.clone(),
                session: launch.session.clone(),
                incarnation: launch.incarnation,
                project_dir: launch.project_dir.clone(),
                harp: launch.harp.clone(),
            });
        }
        for run in started {
            self.adopt_one(Adopted {
                run: run.run.clone(),
                session: run.session.clone(),
                incarnation: run.incarnation,
                project_dir: run.project_dir.clone(),
                harp: run.harp.clone(),
            });
        }
    }

    fn adopt_one(&mut self, adopted: Adopted) {
        let run = text(&adopted.run);
        if self.adopted.contains_key(&run) {
            return;
        }
        (self.say)(&format!(
            "{}: adopted its run {run}: its owner is alive; its end is this daemon's",
            adopted.session
        ));
        self.adopted.insert(run, adopted);
    }

    /// The runs it adopted, by their run's root (text).
    #[cfg(test)]
    pub(crate) fn adopted_runs(&self) -> &std::collections::BTreeMap<String, Adopted> {
        &self.adopted
    }

    /// The adopted runs' end path, one round: each whose run ended has its
    /// incarnation ended and its checkout let go; each whose frontend is
    /// gone without reporting is ended as a kill (started) or orphaned
    /// (never started). Whether it did anything.
    pub(crate) async fn end_the_adopted<S: ReadStore + Store + Processed>(
        &mut self,
        store: &S,
        catalog: &Catalog,
    ) -> bool {
        if self.adopted.is_empty() {
            return false;
        }
        // Where a run is, once its session's mint is seen.
        let started = match self.caught_up_launches(store, catalog).await {
            Ok((_, started)) => started,
            Err(why) => {
                (self.say)(&format!("the adopted runs' catch-up failed: {why}"));
                return false;
            }
        };
        let mut busy = false;
        let runs: Vec<String> = self.adopted.keys().cloned().collect();
        for run in runs {
            let Some(mut adopted) = self.adopted.get(&run).cloned() else {
                continue;
            };
            if let Some(now) = started.iter().find(|s| s.run == adopted.run) {
                adopted.project_dir.clone_from(&now.project_dir);
                adopted.harp.clone_from(&now.harp);
                self.adopted.insert(run.clone(), adopted.clone());
            }
            busy |= self.end_one(&run, &adopted).await;
        }
        busy
    }

    /// One adopted run's round: whether it did anything. A run its frontend
    /// ended (its exit report, or its failed launch) has its incarnation
    /// ended and its checkout let go; one the lease's alarm ended is
    /// [`Daemon::follow_up_lapsed`]'s, and is no longer adopted.
    async fn end_one(&mut self, run: &str, adopted: &Adopted) -> bool {
        let Some(read) = self.run_read(adopted).await else {
            return false;
        };
        let Some(cause) = read.ended else {
            return false;
        };
        self.ended(run, adopted, &read, cause).await;
        true
    }

    /// `adopted`'s run stream, as its end path reads it; none (said) when it
    /// cannot be read.
    async fn run_read(&mut self, adopted: &Adopted) -> Option<Read> {
        let cover = angzarr_embedded::v1::Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(adopted.run.clone()),
            edition: None,
        };
        match self.edge.events(&cover, 0).await {
            Ok(pages) => Some(read(&pages)),
            Err(e) => {
                (self.say)(&format!("{}: its run's stream: {e}", adopted.session));
                None
            }
        }
    }

    /// The adopted run `run` ended (`cause`): its incarnation ended, its
    /// checkout let go WIP-safe, and it is no longer adopted.
    async fn ended(&mut self, run: &str, adopted: &Adopted, read: &Read, cause: runs::EndCause) {
        let lapsed = matches!(
            cause,
            runs::EndCause::LaunchOrphaned | runs::EndCause::RunnerLoss
        );
        if !lapsed {
            let why = match read.started {
                Some(_) => RUNNER_EXIT,
                None => LAUNCH_FAILED,
            };
            let facts = Facts::new(Arc::clone(&self.edge));
            match facts
                .incarnation_ended(&adopted.session, adopted.incarnation, why)
                .await
            {
                Ok(_) => (self.say)(&format!(
                    "{}: its adopted run ended; its incarnation {} ended {why}",
                    adopted.session, adopted.incarnation
                )),
                Err(e) => (self.say)(&format!(
                    "{}: its incarnation's end not recorded: {e}",
                    adopted.session
                )),
            }
            let workspace = read.started.clone().unwrap_or_default();
            self.let_go_of_checkout(adopted, workspace);
        }
        self.adopted.remove(run);
    }

    /// An adopted run's checkout let go, WIP-safe, as the sweep lets a lost
    /// run's go (only one under ctxloom's own `worktrees`).
    fn let_go_of_checkout(&mut self, adopted: &Adopted, workspace: String) {
        let Some(releases) = self.releases() else {
            return;
        };
        let swept = Swept {
            run: adopted.run.clone(),
            session: adopted.session.clone(),
            incarnation: adopted.incarnation,
            started: true,
            project_dir: adopted.project_dir.clone(),
            workspace,
            released: Released::Nothing,
        };
        match releases.release(&swept) {
            Released::Nothing => {}
            Released::Removed(path) => {
                (self.say)(&format!("{}: its checkout {path} removed", adopted.session));
            }
            Released::Left { path, why } => {
                (self.say)(&format!(
                    "{}: its checkout {path} left: {why}",
                    adopted.session
                ));
            }
        }
    }
}

#[cfg(test)]
#[path = "adopt.test.rs"]
mod tests;
