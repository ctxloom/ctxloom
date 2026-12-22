//! A daemon dying under a live run (owner, 2026-11-14; 2026-12-17: "runs should be able to
//! outlive their daemon and be readopted, transparently"): the daemon that prepared an interactive session
//! ([`crate::Terminals`]) would have ended its incarnation and let its
//! checkout go once its frontend reported the TUI's exit; killed, nobody
//! would. So a new daemon ADOPTS, at its start ([`Daemon::start_up`]), every
//! run the store holds (a run owed a runner or started: a restart ends none, and each holder, a
//! live frontend's or runner's or a dead daemon's, is judged by its lease from this daemon's
//! first sight of it, with a grace), and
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

use angzarr_embedded::v1::{event_page, EventPage, Uuid};
use angzarr_embedded::Payload;
use daemon_board::{PendingLaunch, StartedRun};
use run_ports::Edge;

use crate::daemon::Daemon;
use run_launcher::{Released, Swept};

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
    /// What its stream said as far as it was read, and the sequence the next
    /// round reads from.
    read: Read,
    pub(crate) next: u64,
}

/// The run's stream, as far as its end path reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Read {
    /// Its `RecordRunnerStarted`'s workspace, once started.
    started: Option<String>,
    /// Its end's cause, once ended.
    ended: Option<runs::EndCause>,
    /// Whether it is a terminal session's run (an interactive one): its end
    /// is told to a watch only once its daemon has spoken (`RunNoticed`).
    terminal: bool,
}

fn text(root: &Uuid) -> String {
    uuid::Uuid::from_slice(&root.value)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// `read` with what `pages`, the stream's next, add to it.
fn read_on(mut read: Read, pages: &[EventPage]) -> Read {
    for page in pages {
        let Some(event_page::Body::Event(any)) = &page.body else {
            continue;
        };
        match runs::RunEvent::from_any(any) {
            Ok(runs::RunEvent::RunEnqueued(enqueued)) => {
                read.terminal = enqueued.mode == runs::RunMode::Interactive;
            }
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
    /// Adopt every run the start left (`owed`, `started`): their
    /// owner is alive, or not proven gone, and none is this daemon's. One a
    /// runner holds (`by_a_runner`, by its session and incarnation) is HOSTED
    /// as well: its runner outlived the daemon that spawned it, and what this
    /// daemon says to a child it hosts (a stop, a close, a hand-over) goes
    /// down that runner's streams once it redials.
    pub(crate) fn adopt(
        &mut self,
        owed: &[PendingLaunch],
        started: &[StartedRun],
        by_a_runner: &dyn Fn(&str, u32) -> bool,
    ) {
        let owed = owed.iter().map(|launch| Adopted {
            run: launch.run.clone(),
            session: launch.session.clone(),
            incarnation: launch.incarnation,
            project_dir: launch.project_dir.clone(),
            harp: launch.harp.clone(),
            read: Read::default(),
            next: 0,
        });
        let started = started.iter().map(|run| Adopted {
            run: run.run.clone(),
            session: run.session.clone(),
            incarnation: run.incarnation,
            project_dir: run.project_dir.clone(),
            harp: run.harp.clone(),
            read: Read::default(),
            next: 0,
        });
        for adopted in owed.chain(started) {
            let hosted = by_a_runner(&adopted.session, adopted.incarnation);
            self.adopt_one(adopted, hosted);
        }
    }

    fn adopt_one(&mut self, adopted: Adopted, by_a_runner: bool) {
        let run = text(&adopted.run);
        if self.adopted.contains_key(&run) {
            return;
        }
        (self.say)(&format!(
            "{}: adopted its run {run}: its owner is alive; its end is this daemon's",
            adopted.session
        ));
        if by_a_runner {
            self.host_adopted(&adopted);
        }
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
    pub(crate) async fn end_the_adopted(&mut self) -> bool {
        if self.adopted.is_empty() {
            return false;
        }
        // Where a run is, once its session's mint is seen.
        let (_, started) = self.launches_now();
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
        if read.terminal {
            self.speak_after_the_exit(adopted).await;
        }
        true
    }

    /// What a terminal session's daemon says of its run after the exit,
    /// which its watch waits for to tell the end: the hosting thread of the
    /// daemon that prepared it records it as its last act, and that thread
    /// died with its daemon, so the daemon that adopted the run says it.
    /// Nothing to say but the word: what the adopted run says of itself is
    /// unchanged, it arrives. Keyed by the run, as the hosting thread keys
    /// it, so the two speaking is once.
    async fn speak_after_the_exit(&mut self, adopted: &Adopted) {
        let run = text(&adopted.run);
        let cover = angzarr_embedded::v1::Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(adopted.run.clone()),
            edition: None,
        };
        let fact = runs::RecordRunNoticed {
            notices: Vec::new(),
        };
        let book = sessions::fact_book(cover, &fact, &format!("noticed:{run}"));
        if let Err(error) = self.edge.record(book).await {
            (self.say)(&format!(
                "{}: its end not told to its watch: {error:?}",
                adopted.session
            ));
        }
    }

    /// `adopted`'s run stream, as its end path reads it, read on from where
    /// the last round got to; none (said) when it cannot be read.
    async fn run_read(&mut self, adopted: &Adopted) -> Option<Read> {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(adopted.run.clone()),
            edition: None,
        };
        match self.edge.events(&cover, adopted.next).await {
            Ok(pages) => {
                let read = read_on(adopted.read.clone(), &pages);
                let next = pages
                    .last()
                    .and_then(|page| page.sequence)
                    .map_or(adopted.next, |at| at.sequence + 1);
                if let Some(held) = self.adopted.get_mut(&text(&adopted.run)) {
                    held.read = read.clone();
                    held.next = next;
                }
                Some(read)
            }
            Err(e) => {
                (self.say)(&format!("{}: its run's stream: {e}", adopted.session));
                None
            }
        }
    }

    /// The adopted run `run` ended (`cause`): its
    /// checkout let go WIP-safe, and it is no longer adopted.
    async fn ended(&mut self, run: &str, adopted: &Adopted, read: &Read, cause: runs::EndCause) {
        let lapsed = matches!(
            cause,
            runs::EndCause::LaunchOrphaned | runs::EndCause::RunnerLoss
        );
        if !lapsed {
            // The run's end is the session's: the run-end policy records it.
            let workspace = read.started.clone().unwrap_or_default();
            self.let_go_of_checkout(adopted, workspace);
        }
        self.adopted.remove(run);
    }

    /// An adopted run's checkout let go, WIP-safe, as a lapsed run's follow-up lets a lost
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
            container: isolation_ports::ContainerReleased::Nothing,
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
pub(crate) mod tests;
