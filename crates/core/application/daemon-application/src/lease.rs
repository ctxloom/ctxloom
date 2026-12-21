//! The daemon's side of a run's lease (P5, pattern 3 of the messages-only
//! design): it takes the lease of a child it enqueues, watches the leases
//! frontends hold (a holder it has not heard from within its lease's time has
//! its lapse recorded, which ends its run), and follows up a run so ended.
//! A holder's being alive is the liveness's, in memory, never an event; the
//! daemon renews no lease of its own. Nothing here probes a lock, a process
//! or a file.

use std::sync::Arc;

use angzarr_embedded::v1::Uuid;
use run_launcher::{LostRun, Reaper, Released};
use run_ports::Edge;
use runs_application::Facts;

use crate::daemon::Daemon;

/// What a lease a frontend holds begins with: the daemon gives such a run a
/// grace at its start, and judges it by its lease alone.
pub(crate) const FRONTEND_HOLDERS: &str = "frontend:";

/// What a lease a runner holds begins with: judged, like a frontend's, by the
/// stream it holds open.
pub(crate) const RUNNER_HOLDERS: &str = "runner:";

/// What a lease a daemon holds begins with (`daemon:<pid>`): the daemon of that
/// process id hosts the run in its own process (a one-shot it runs, a session
/// it prepared for a frontend). Another daemon's is the lease of a daemon that
/// is gone, which renews nothing: it is judged, like any, from this daemon's
/// first sight of it, and lapses when its time runs out.
pub(crate) const DAEMON_HOLDERS: &str = "daemon:";

/// The holder a run's runner takes its lease as: the run itself, so the stream
/// it holds (its `Attach`) names the lease it keeps.
pub fn runner_holder(run: &str) -> String {
    format!("{RUNNER_HOLDERS}{run}")
}

/// Whether the lease `holder` holds is judged by the liveness: every holder's
/// is, but this daemon's own, which lives as long as this process does.
fn judged(holder: &str, own: &str) -> bool {
    holder != own
        && [FRONTEND_HOLDERS, RUNNER_HOLDERS, DAEMON_HOLDERS]
            .iter()
            .any(|kind| holder.starts_with(kind))
}

/// The text of the root of `session`'s run of `incarnation`: what the
/// liveness names a lease by.
pub(crate) fn run_text(session: &str, incarnation: u32) -> String {
    let root = runs::run_root(session, incarnation);
    uuid::Uuid::from_slice(&root.value)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// A run root's text as its stream's root; [`sessions::IdInvalid`] for a text
/// that is none.
pub(crate) fn root_of(text: &str) -> Result<Uuid, sessions::IdInvalid> {
    let id = sessions::parse_id(text)?;
    Ok(Uuid::from_bytes(*id.as_bytes()))
}

impl<E: Edge + 'static> Daemon<E> {
    /// Take the lease of `run` (its root as text) as `holder`: it holds the
    /// run from its enqueue, until its end or another holder\'s take.
    pub(crate) async fn take_lease(&mut self, run: &str, holder: &str) {
        let root = match root_of(run) {
            Ok(root) => root,
            Err(invalid) => {
                (self.say)(&format!("{run}: its lease not recorded: {invalid}"));
                return;
            }
        };
        let book = runs_application::lease_taken_book(&root, holder, self.lease_seconds);
        if let Err(error) = Facts::new(Arc::clone(&self.edge)).lease(book).await {
            (self.say)(&format!("{run}: its lease not recorded: {error:?}"));
        }
    }

    /// Record the lapse of each lease whose holder the liveness has not heard
    /// from within the lease's time (the daemon's own is no one's to judge).
    /// A restarted daemon has heard no one: each holder has its full time from
    /// this daemon's first sight of its lease. Nothing is
    /// recorded for a holder that is alive: its open stream is the liveness's
    /// and goes no further. Whether it recorded any.
    pub(crate) async fn watch_leases(&mut self) -> bool {
        let Some(liveness) = self.liveness.as_ref() else {
            return false;
        };
        let open: Vec<crate::Open> = self
            .board
            .projector()
            .board()
            .leases()
            .into_iter()
            .filter(|lease| judged(&lease.holder, &self.holder))
            .map(|lease| crate::Open {
                run: run_text(&lease.session, lease.incarnation),
                holder: lease.holder,
                ttl_seconds: lease.ttl_seconds,
            })
            .collect();
        let lapsed = [FRONTEND_HOLDERS, RUNNER_HOLDERS, DAEMON_HOLDERS]
            .into_iter()
            .flat_map(|kind| {
                let of_kind: Vec<crate::Open> = open
                    .iter()
                    .filter(|lease| lease.holder.starts_with(kind))
                    .cloned()
                    .collect();
                liveness.lapsed_within(kind, &of_kind)
            })
            .collect::<Vec<_>>();
        let facts = Facts::new(Arc::clone(&self.edge));
        for (run, holder) in &lapsed {
            let Ok(root) = root_of(run) else { continue };
            let book = runs_application::lease_lapsed_book(&root, holder, self.started);
            if let Err(error) = facts.lease(book).await {
                (self.say)(&format!("{run}: its lapse not recorded: {error:?}"));
            }
        }
        !lapsed.is_empty()
    }

    /// What follows each run the scheduler\'s alarm ended for want of a
    /// renewal, as the board has it: its incarnation ended `orphaned`, its
    /// checkout let go WIP-safe. Whether it did any.
    pub(crate) async fn follow_up_lapsed(&mut self) -> bool {
        let lost: Vec<LostRun> = {
            let board = self.board.projector().board();
            board
                .lapsed()
                .into_iter()
                .filter_map(|lapsed| {
                    let place = board.session(&lapsed.session);
                    let run = match root_of(&lapsed.run) {
                        Ok(run) => run,
                        Err(invalid) => {
                            (self.say)(&format!(
                                "{}: its follow-up was dropped: {invalid}",
                                lapsed.run
                            ));
                            return None;
                        }
                    };
                    Some(LostRun {
                        run,
                        harp: place.map(|s| s.harp.clone()).unwrap_or_default(),
                        project_dir: place.map(|s| s.project_dir.clone()).unwrap_or_default(),
                        session: lapsed.session,
                        incarnation: lapsed.incarnation,
                        started: lapsed.started,
                        ended: true,
                    })
                })
                .collect()
        };
        if lost.is_empty() {
            return false;
        }
        match self.reaped(&lost).await {
            // A skipped run was ended and released: work done, as a swept one is.
            Ok(reaped) => !(reaped.swept.is_empty() && reaped.skipped.is_empty()),
            Err(why) => {
                (self.say)(&format!("a lapsed run\'s follow-up failed: {why}"));
                false
            }
        }
    }

    /// The text of each of `lost` whose session was minted on a container
    /// runtime, as the board has it: the only runs that can have left a
    /// container.
    fn container_runs_of(&self, lost: &[LostRun]) -> std::collections::BTreeSet<String> {
        let board = self.board.projector();
        let board = board.board();
        lost.iter()
            .filter(|run| {
                board.session(&run.session).is_some_and(|held| {
                    isolation_axes::Runtime::CONTAINER_WORDS.contains(&held.runtime.as_str())
                })
            })
            .filter_map(|run| uuid::Uuid::from_slice(&run.run.value).ok())
            .map(|run| run.hyphenated().to_string())
            .collect()
    }

    /// Follow up `lost`, ending the ones whose end is owed, and say each.
    /// What it did: the runs followed up, and the ones it could only end.
    pub(crate) async fn reaped(
        &mut self,
        lost: &[LostRun],
    ) -> Result<run_launcher::Reaped, String> {
        let mut reaper = Reaper::new(Arc::clone(&self.edge));
        if let Some(releases) = self.releases() {
            reaper = reaper.releasing(releases);
        }
        if let Some(containers) = &self.container_releases {
            reaper = reaper.removing(Arc::new(OfContainerRuns {
                inner: Arc::clone(containers),
                runs: self.container_runs_of(lost),
            }));
        }
        let reaped = reaper
            .reap(lost)
            .await
            .map_err(|e| coded_diagnostic::Diagnostic::code(&e).to_string())?;
        for run in &reaped.skipped {
            (self.say)(&format!(
                "{}: its holder is gone; the run {} ended, its follow-up skipped: {}",
                run.session, run.run, run.why
            ));
            self.say_released(&run.session, &run.container, &run.released);
        }
        for run in &reaped.swept {
            (self.say)(&format!(
                "{}: its holder is gone; ended {}",
                run.session,
                match run.started {
                    true => "runner-lost",
                    false => "launch-orphaned",
                }
            ));
            if let Some(why) = self.unflushed.remove(&run.session) {
                (self.say)(&format!(
                    "{}: ended {} without what its hold held: {why}",
                    run.session,
                    match run.started {
                        true => "runner-lost",
                        false => "launch-orphaned",
                    }
                ));
            }
            self.say_released(&run.session, &run.container, &run.released);
        }
        Ok(reaped)
    }

    /// Say what the release of an ended run's containers and checkout came to.
    fn say_released(
        &mut self,
        session: &str,
        container: &isolation_ports::ContainerReleased,
        released: &Released,
    ) {
        match container {
            isolation_ports::ContainerReleased::Nothing => {}
            isolation_ports::ContainerReleased::Removed => {
                (self.say)(&format!("{session}: its container removed"));
            }
            isolation_ports::ContainerReleased::Left(why) => {
                (self.say)(&format!("{session}: its container left: {why}"));
            }
        }
        match released {
            Released::Nothing => {}
            Released::Removed(path) => {
                (self.say)(&format!("{session}: its checkout {path} removed"));
            }
            Released::Left { path, why } => {
                (self.say)(&format!("{session}: its checkout {path} left: {why}"))
            }
        }
    }

    /// The live interactive frontends: each open lease a `frontend:<pid>`
    /// holder holds, as its process id and its run's root text. This is the
    /// whole of "who is live": nothing scans a file or probes a lock.
    pub fn live_frontends(&self) -> Vec<(u32, String)> {
        self.board
            .projector()
            .board()
            .leases()
            .into_iter()
            .filter_map(|lease| {
                let pid = lease
                    .holder
                    .strip_prefix(FRONTEND_HOLDERS)?
                    .parse::<u32>()
                    .ok()?;
                let root = runs::run_root(&lease.session, lease.incarnation);
                let run = uuid::Uuid::from_slice(&root.value).ok()?.hyphenated();
                Some((pid, run.to_string()))
            })
            .collect()
    }

    /// The process ids of the live frontends.
    pub fn frontend_pids(&self) -> Vec<u32> {
        self.live_frontends()
            .into_iter()
            .map(|(pid, _)| pid)
            .collect()
    }

    /// Tell each live frontend that its run will be stopped in `left`, with
    /// `text` for its human (`RequestDrain` on its run's stream, keyed by the
    /// run and the deadline, so a resend is a duplicate); the pids told. The
    /// deadline is `left` on the daemon's wall clock: without one nothing is
    /// told.
    pub async fn notify_frontends(&mut self, text: &str, left: std::time::Duration) -> Vec<u32> {
        let Some(wall) = self.dated.clone() else {
            (self.say)("the frontends were not told of the drain: no wall clock");
            return Vec::new();
        };
        let mut deadline = wall.now();
        deadline.seconds += i64::try_from(left.as_secs()).unwrap_or(i64::MAX);
        let live = self.live_frontends();
        for (_, run) in &live {
            let Ok(root) = root_of(run) else {
                (self.say)(&format!("{run}: its holder was not told: no run id"));
                continue;
            };
            let cover = angzarr_embedded::v1::Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
                root: Some(root),
                edition: None,
            };
            let command = runs::RequestDrain {
                deadline,
                text: text.to_string(),
            };
            let key = format!("drain:{run}:{}", deadline.seconds);
            let book = sessions::keyed_book(cover, &command, &key);
            if let Err(error) = self.edge.handle(book).await {
                (self.say)(&format!("{run}: its holder was not told: {error:?}"));
            }
        }
        live.into_iter().map(|(pid, _)| pid).collect()
    }

    /// Ask each live frontend to stop (`RequestStop` on its run's stream,
    /// once), for `reason`; the pids asked.
    pub async fn stop_frontends(&mut self, reason: &str) -> Vec<u32> {
        let live = self.live_frontends();
        for (_, run) in &live {
            if self.asked_to_stop.insert(run.clone()) {
                self.ask_stop(run, reason).await;
            }
        }
        live.into_iter().map(|(pid, _)| pid).collect()
    }
}

/// The container leg, asked only of the runs that ran in a container: a host
/// run's sweep never reaches the machine's container engine, so it is neither
/// delayed by it nor able to touch it.
struct OfContainerRuns {
    inner: Arc<dyn isolation_ports::ContainerReleases>,
    runs: std::collections::BTreeSet<String>,
}

impl isolation_ports::ContainerReleases for OfContainerRuns {
    fn release(&self, run: &str) -> isolation_ports::ContainerReleased {
        match self.runs.contains(run) {
            true => self.inner.release(run),
            false => isolation_ports::ContainerReleased::Nothing,
        }
    }
}
