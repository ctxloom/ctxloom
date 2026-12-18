//! The launches the board answers (U4b: the pending-launches read model folded into the board).
//!
//! The board already folds every run stream with the run aggregate and every session stream with
//! the session aggregate, so which runs are owed a runner, which have been started and who holds
//! the leases on them are read off the folded states at read time, not folded again in a model of
//! their own.
//!
//! A run is owed a runner from its `RunEnqueued` until the launcher says it made the runner
//! (`RunnerStartedRecorded`) or its end (`RunEnded`, whatever the cause). The runner's own sign of
//! life (`TurnStartedRecorded`) is not the launch. A run is STARTED from its
//! `RunnerStartedRecorded` until its `RunEnded` (ruling 93), listed with its session's project and
//! harp (where its session's lock is): a launcher that finds one whose session's lock is free knows
//! its owner is gone. A run owed a runner carries its session's place, once its mint is seen; who
//! owns it is its lease's holder ([`Board::leases`]).

use runs::RunMode;

use crate::Board;

/// A run owed a runner.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingLaunch {
    /// The run's stream root.
    pub run: angzarr_embedded::v1::Uuid,
    /// The session's id text, as the run names it.
    pub session: String,
    pub incarnation: u32,
    pub mode: RunMode,
    /// The session's project directory and harp, as its stream says them now
    /// (its mint's); empty until its mint is seen. A run adopted while owed a
    /// runner lets its checkout go in this project once it ends, even when
    /// it was started and ended before it was ever listed as started.
    pub project_dir: String,
    /// The session's project, by id (its mint's): whose seal key opens the
    /// run's sealed values.
    pub project_id: String,
    pub harp: String,
    /// What the run's plan decided, as its `RunEnqueued` recorded it: the
    /// launcher acts on this alone (P3: nothing is handed to the launcher).
    /// None for a run enqueued before the record existed.
    pub spec: Option<runs::LaunchSpec>,
    /// What the run was given, as its enqueue recorded it (the permissions
    /// document its engine is handed among it).
    pub grant: Option<runs::Grant>,
    /// What the session's own events say of the launch: its engine and
    /// workspace axis (the mint's), the agent its incarnation's loadout
    /// named, and the engine's own session it resumes (the one bound when the
    /// incarnation is a later one). Empty until recorded.
    pub engine: String,
    pub workspace: Option<String>,
    pub agent: String,
    pub resume: Option<String>,
}

/// A run whose runner was started and that has not ended, with where its
/// session's lock is (ruling 93): a started run whose session's lock is free
/// has lost its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartedRun {
    /// The run's stream root.
    pub run: angzarr_embedded::v1::Uuid,
    /// The session's id text.
    pub session: String,
    pub incarnation: u32,
    /// The session's project directory and harp, as its stream says them now
    /// (a harp never changes, S55); empty until its mint is seen.
    pub project_dir: String,
    pub harp: String,
}

/// One open lease: who says a run is still looked after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenLease {
    /// The run's session, as the run names it, and its incarnation.
    pub session: String,
    pub incarnation: u32,
    /// Who holds it, as the holder named itself (`frontend:4242`, `daemon:17`).
    pub holder: String,
    /// How long it lasts from its take.
    pub ttl_seconds: u32,
    /// Whether the run's runner was started: what its lapse ends the run as
    /// (runner loss), as against a run still owed a runner (orphaned).
    pub started: bool,
}

impl Board {
    /// The runs the board holds that are enqueued and not ended, with the place of their session,
    /// by session then incarnation.
    fn open_runs(&self) -> Vec<(&crate::RunFold, PendingLaunch)> {
        let mut open: Vec<(&crate::RunFold, PendingLaunch)> = self
            .runs
            .values()
            .filter(|run| run.live())
            .map(|run| (run, self.launch_of_run(run)))
            .collect();
        open.sort_by(|a, b| (&a.1.session, a.1.incarnation).cmp(&(&b.1.session, b.1.incarnation)));
        open
    }

    fn launch_of_run(&self, run: &crate::RunFold) -> PendingLaunch {
        let state = &run.state;
        let session = self.session(&state.session);
        let minted = session.is_some_and(|s| !s.harp.is_empty());
        let place = session.filter(|_| minted).cloned().unwrap_or_default();
        PendingLaunch {
            run: runs::run_root(&state.session, state.incarnation),
            session: state.session.clone(),
            incarnation: state.incarnation,
            mode: state.mode.unwrap_or(RunMode::OneShot),
            project_dir: place.project_dir,
            project_id: place.project_id,
            harp: place.harp,
            spec: run.spec.clone(),
            grant: state.grant.clone(),
            engine: place.engine,
            workspace: minted.then_some(place.workspace),
            agent: state
                .loadout
                .as_ref()
                .map(|loadout| loadout.agent.clone())
                .unwrap_or_default(),
            resume: (!place.native_id.is_empty()).then_some(place.native_id),
        }
    }

    /// The runs owed a runner, by session then incarnation.
    pub fn launches(&self) -> Vec<PendingLaunch> {
        self.open_runs()
            .into_iter()
            .filter(|(run, _)| run.state.runner_started.is_none())
            .map(|(_, launch)| launch)
            .collect()
    }

    /// The runs a launcher may act on now: owed a runner AND their session has its mint and its
    /// loadout for the run's incarnation recorded (P3, owner ruling 2026-11-25). The condition is
    /// on the FOLDED STATE of the streams, never on delivery order: angzarr orders events within a
    /// stream only, so the run's enqueue may be seen before, after or between the session's mint
    /// and the run's loadout.
    pub fn launchable(&self) -> Vec<PendingLaunch> {
        self.open_runs()
            .into_iter()
            .filter(|(run, launch)| {
                run.state.runner_started.is_none()
                    && run.state.loadout.is_some()
                    && self
                        .session(&launch.session)
                        .is_some_and(|s| !s.harp.is_empty())
            })
            .map(|(_, launch)| launch)
            .collect()
    }

    /// The runs started and not ended, by session then incarnation (ruling 93).
    pub fn started(&self) -> Vec<StartedRun> {
        self.open_runs()
            .into_iter()
            .filter(|(run, _)| run.state.runner_started.is_some())
            .map(|(_, launch)| StartedRun {
                run: launch.run,
                session: launch.session,
                incarnation: launch.incarnation,
                project_dir: launch.project_dir,
                harp: launch.harp,
            })
            .collect()
    }

    /// The leases open on the runs, with their holders: who says each run is still looked after.
    /// A run enqueued and never leased holds nothing and is not listed.
    pub fn leases(&self) -> Vec<OpenLease> {
        self.open_runs()
            .into_iter()
            .filter_map(|(run, launch)| {
                run.state.lease.as_ref().map(|lease| OpenLease {
                    session: launch.session,
                    incarnation: launch.incarnation,
                    holder: lease.holder.clone(),
                    ttl_seconds: lease.ttl_seconds,
                    started: run.state.runner_started.is_some(),
                })
            })
            .collect()
    }
}
