//! The work that the reactors start and the facts that come of it. A reactor only starts: it hands the work to a task and
//! returns, so that a call that angzarr gives up after thirty seconds is never held by a slow lock, a slow kill or a slow git.
//! What came of the work arrives as a fact of the worker.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use words::domain::Ending as RunEnding;
use worker::domain::WorkerClient;
use worker_ports::{At, WorkerName};
use worker_rules::run_root;

use crate::facts::WorkerFacts;
use crate::shop::{cover, events, Handle, Unreadable, LIMIT};
use worker_ports::outside::Outside;

/// How long a fact that could not be told waits before it is told again, by ctxloom's clock.
const RETRY: Duration = Duration::from_secs(1);

/// The worker's name, from the id of one of its runs: what comes before the number.
pub fn worker_of(run: &str) -> &str {
    run.rsplit_once('.').map_or(run, |(worker, _)| worker)
}

/// The moment that a fact says, as the application's own type.
pub fn stamp(at: At) -> Timestamp {
    Timestamp::UNIX_EPOCH
        .checked_add(at.since_epoch())
        .unwrap_or(Timestamp::MAX)
}

/// The root of a run's stream.
pub fn run_uuid(run: &str) -> Uuid {
    Uuid::from_bytes(run_root(run))
}

/// What the reactors share: the application (once it has started), the outside world, and which runs this process already
/// started or watches, so that a second delivery of the same event does the work once.
#[derive(Clone)]
pub struct Work {
    pub handle: Handle,
    pub outside: Outside,
    started: Arc<Mutex<BTreeSet<String>>>,
    /// Only one worktree is made or given back at a time: the reactor that gives it back and the command that asks what became
    /// of it never run git on one folder together.
    trees: Arc<tokio::sync::Mutex<()>>,
    /// Counts the runs that ended, so that a wait for one is told.
    ended: Arc<tokio::sync::watch::Sender<u64>>,
    watched: Arc<Mutex<BTreeSet<String>>>,
    /// One gate for each worker that has children: a child's start holds it for reading, a close of the worker for writing. In memory
    /// only, which is allowed: see `closing`.
    families: Arc<Mutex<std::collections::BTreeMap<String, Arc<tokio::sync::RwLock<()>>>>>,
    /// One lock for each call that is being answered: a call that is asked twice at the same moment is answered by one at a time.
    calls: Arc<Mutex<std::collections::BTreeMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>>,
    /// The tries of a title that this process asked for.
    titles: Arc<Mutex<BTreeSet<(String, u32, u32)>>>,
    /// What the runners told of the turns that run, which watchers are shown.
    pub texts: Arc<crate::open_text::OpenTexts>,
}

/// What a close of a tree answered.
pub type TreeClosed = Result<tree_ports::Closed, tree_ports::TreeError>;

/// What a look at a run's kept record found.
pub enum Kept {
    /// Read.
    Read(crate::recorded::Recorded),
    /// There is none.
    None,
    /// It could not be read (said in the log): not the same as none, and what the person is shown may lack turns.
    Unreadable,
    /// Its runner lives and it is in an older form than this build's: not opened, and nothing is known of it.
    Behind,
}

impl Work {
    pub fn new(handle: Handle, outside: Outside) -> Work {
        Work {
            handle,
            outside,
            started: Arc::default(),
            trees: Arc::default(),
            ended: Arc::new(tokio::sync::watch::channel(0).0),
            watched: Arc::default(),
            families: Arc::default(),
            calls: Arc::default(),
            titles: Arc::default(),
            texts: Arc::default(),
        }
    }

    /// Holds the one answer of `call` at a time. A repeat that comes while the first is still at work waits for it, and then finds what the
    /// record says of it. The lock is in memory only: what survives a restart is the record, which every answer reads first.
    pub async fn one_at_a_time(&self, call: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
            calls.retain(|_, lock| lock.strong_count() > 0);
            match calls.get(call).and_then(std::sync::Weak::upgrade) {
                Some(lock) => lock,
                None => {
                    let lock = Arc::new(tokio::sync::Mutex::new(()));
                    calls.insert(call.to_owned(), Arc::downgrade(&lock));
                    lock
                }
            }
        };
        lock.lock_owned().await
    }

    /// The gate of a worker's family: see `closing`.
    pub fn family(&self, worker: &str) -> Arc<tokio::sync::RwLock<()>> {
        self.families
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(worker.to_owned())
            .or_default()
            .clone()
    }

    /// The facts of a worker's stream, read now; a record that cannot be read is no record of nothing.
    pub async fn facts(&self, worker: &str) -> Result<WorkerFacts, Unreadable> {
        let shop = self.handle.shop().ok_or_else(|| Unreadable {
            why: "the daemon has not started".to_owned(),
        })?;
        Ok(WorkerFacts::of(&events(&shop, &cover(worker)).await?))
    }

    /// One line in the daemon's log, with what failed and why (a code, never the contents of a message).
    pub fn log(&self, what: &str, why: impl std::fmt::Display) {
        self.outside.log.line(&format!("{what}: {why}"));
    }

    /// Says that this run is being started by this process; false when it already was.
    pub fn first_start(&self, run: &str) -> bool {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.to_owned())
    }

    /// Whether this process started the runner of this run.
    pub fn started_here(&self, run: &str) -> bool {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(run)
    }

    /// Says that this process asks for this try of this worker's title; false when it already did.
    pub fn first_title(&self, worker: &str, key: u32, attempt: u32) -> bool {
        self.titles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((worker.to_owned(), key, attempt))
    }

    /// Says that this run's runner is being watched; false when it already was.
    pub fn first_watch(&self, run: &str) -> bool {
        self.watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.to_owned())
    }

    pub fn unwatch(&self, run: &str) {
        self.watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(run);
    }

    /// What a stop is given to be confirmed in: the setting, or ten seconds when the settings cannot be read.
    pub fn stop_wait(&self) -> Duration {
        self.outside
            .config
            .times()
            .map_or(Duration::from_secs(10), |t| t.stop_wait)
    }

    /// Tells the worker that its runner is gone and reported no end: an end like any other, as a loss. The worker decides what it is,
    /// and ignores it when the run's end was recorded meanwhile. Tried again, after a second of ctxloom's clock, until the worker has
    /// it: or the worker would hang with a run that nobody lives.
    pub async fn runner_gone(&self, run: &str) {
        // What its record says of its end, if the runner got so far: its agent's exit, which it was to tell and could not.
        let recorded = self.recorded(run).await;
        let over = recorded.as_ref().and_then(|r| r.over.clone());
        // What its agent was handed, and the runner was cut off before it could say so: the record is the run's own.
        let taken = recorded
            .as_ref()
            .map(|r| r.handed.clone())
            .unwrap_or_default();
        let finished = recorded.map(|r| r.finished).unwrap_or_default();
        loop {
            // SYNC-REQUIRED: what was taken is said before the end, which the worker ignores for a run that is over; and what a
            // finished turn answered is said before it too, or the end would count it as given and not answered: perhaps lost.
            let done = match self.tell_taken(run, &taken, &finished).await {
                Ok(()) => self.try_gone(run, over.as_ref()).await,
                Err(why) => Err(why),
            };
            match done {
                Ok(()) => return,
                Err(why) => {
                    self.log("a runner's loss could not be told to its worker", &why);
                    let clock = Arc::clone(&self.outside.clock);
                    let now = clock.now();
                    clock
                        .sleep_until(now.checked_add(RETRY).unwrap_or(now))
                        .await;
                }
            }
        }
    }

    /// The messages that the record holds as handed over are handed over, as the runner would have said. Said before the run's
    /// end, which is the worker's to count what was given and not answered (a worker ignores it when it already knows, or the run is over).
    async fn tell_taken(
        &self,
        run: &str,
        taken: &[String],
        finished: &[crate::recorded::Finished],
    ) -> Result<(), String> {
        let shop = self
            .handle
            .shop()
            .ok_or_else(|| "the daemon has not started".to_owned())?;
        for id in taken {
            WorkerClient::new(shop.clone())
                .record_handed_over(crate::shop::root(worker_of(run)))
                .run(run)
                .message(id)
                .send(&format!("gone-handed-{run}-{id}"), LIMIT)
                .await
                .map_err(|e| e.to_string())?;
        }
        // The turns that the record holds as finished, as the runner would have told them, and the worker has not been told.
        let told = self
            .facts(worker_of(run))
            .await
            .map_err(|e| e.to_string())?
            .turns_told;
        for turn in finished
            .iter()
            .filter(|turn| !told.contains(&(run.to_owned(), turn.turn)))
        {
            WorkerClient::new(shop.clone())
                .record_turn_done(crate::shop::root(worker_of(run)))
                .run(run)
                .messages(turn.messages.clone())
                .how(turn.how)
                .text(runner_wire::limits::worker_copy(&turn.text))
                .turn(turn.turn)
                .pieces(0)
                .send(&format!("gone-turn-{run}-{}", turn.turn), LIMIT)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// What the kept record of `run` says, read only: of a run whose runner is gone (the record is brought forward first, if it is
    /// older: see `run-records`).
    pub async fn recorded(&self, run: &str) -> Option<crate::recorded::Recorded> {
        // A runner that holds the worker's lock may be the one of this run, which has not let go: its record is not brought forward.
        let held = self
            .outside
            .locks
            .is_held(&Self::name(worker_of(run)))
            .unwrap_or(true);
        let runner = if held {
            worker_ports::Runner::Lives
        } else {
            worker_ports::Runner::Gone
        };
        match self.kept(run, runner).await {
            Kept::Read(recorded) => Some(recorded),
            Kept::None | Kept::Unreadable | Kept::Behind => None,
        }
    }

    /// What the kept record of `run` is: read, not there, or (of a runner that lives, in an older form than this build's) not opened.
    pub async fn kept(&self, run: &str, runner: worker_ports::Runner) -> Kept {
        let worker = Self::name(worker_of(run));
        match self.outside.records.pages(&worker, run, runner).await {
            Ok(worker_ports::Record::Pages(pages)) => Kept::Read(crate::recorded::recorded(
                &crate::recorded::events_of(&pages),
            )),
            Ok(worker_ports::Record::Absent) => Kept::None,
            Ok(worker_ports::Record::Behind) => Kept::Behind,
            Err(why) => {
                self.log("the record of a run could not be read", why);
                Kept::Unreadable
            }
        }
    }

    /// The stop that the worker waits on is overdue: said to the worker as the alarm of it says it, so that `StopOverdue` is on record
    /// whichever comes first, the alarm or the start's own look. Said twice it is one event: the worker forgets the stop's time once
    /// it is overdue, and the id of the fact is the run's.
    pub async fn stop_is_overdue(
        &self,
        worker: &str,
        run: &str,
        by: Timestamp,
    ) -> Result<(), String> {
        let shop = self
            .handle
            .shop()
            .ok_or_else(|| "the daemon has not started".to_owned())?;
        WorkerClient::new(shop)
            .record_alarm(crate::shop::root(worker))
            .alarm_id(worker::STOP)
            .at(by)
            .send(&format!("overdue-{run}"), LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn try_gone(&self, run: &str, over: Option<&run::domain::RunOver>) -> Result<(), String> {
        let shop = self
            .handle
            .shop()
            .ok_or_else(|| "the daemon has not started".to_owned())?;
        // A run whose record holds its end by the agent's own exit, a stop or a start that failed ended so, and not by the loss of
        // its runner. A usage limit is not taken from it (its time is not in the record's end): the loss stands.
        if let Some(over) = over.filter(|o| !matches!(o.ending, words::domain::Ending::Limit)) {
            use words::domain::Ending as Of;
            let ending = match over.ending {
                Of::Exited => RunEnding::Exited,
                Of::Killed => RunEnding::Killed,
                Of::Stopped => RunEnding::Stopped,
                Of::CouldNotStart => RunEnding::CouldNotStart,
                Of::Upgrade => RunEnding::Upgrade,
                Of::Cleared => RunEnding::Cleared,
                // Told to the worker by the runner itself, and not by the record of a run that never began.
                Of::RecordDamaged => RunEnding::RecordDamaged,
                Of::OldAgentRuns => RunEnding::OldAgentRuns,
                Of::GuardLost => RunEnding::GuardLost,
                Of::StartRefused => RunEnding::StartRefused,
                Of::Limit | Of::Lost => RunEnding::Lost,
            };
            return WorkerClient::new(shop)
                .record_run_ended(crate::shop::root(worker_of(run)))
                .run(run)
                .ending(ending)
                .code(over.code)
                .signal(over.signal)
                .at(stamp(self.outside.clock.now()))
                .limit_until(Timestamp::UNIX_EPOCH)
                .detail(match over.ending {
                    Of::CouldNotStart => over.detail.clone(),
                    _ => String::new(),
                })
                .send(&format!("gone-{run}"), LIMIT)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
        WorkerClient::new(shop)
            .record_runner_gone(crate::shop::root(worker_of(run)))
            .run(run)
            .at(stamp(self.outside.clock.now()))
            .send(&format!("gone-{run}"), LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The run's end, said as a fact: for a start that failed.
    pub fn could_not_start(&self, run: &str, why: &str) -> worker::domain::RecordRunEnded {
        worker::domain::RecordRunEnded {
            run: run.to_owned(),
            ending: RunEnding::CouldNotStart,
            code: 0,
            signal: 0,
            at: stamp(self.outside.clock.now()),
            limit_until: Timestamp::UNIX_EPOCH,
            detail: why.to_owned(),
        }
    }

    /// The failed start of `run` told to its worker, once: a wish that waited for the lock has no reaction to carry the fact.
    pub async fn tell_could_not_start(&self, run: &str, why: &str) {
        let Some(shop) = self.handle.shop() else {
            return;
        };
        let told = WorkerClient::new(shop)
            .record_run_ended(crate::shop::root(worker_of(run)))
            .run(run)
            .ending(RunEnding::CouldNotStart)
            .code(0)
            .signal(0)
            .at(stamp(self.outside.clock.now()))
            .limit_until(Timestamp::UNIX_EPOCH)
            .detail(why)
            .send(&format!("could-not-start-{run}"), LIMIT)
            .await;
        if let Err(e) = told {
            self.log("a start that failed could not be told to its worker", e);
        }
    }

    /// What the start of the run that lives says that the person is to know: the worker goes on without something. Told once, and it
    /// stands in the person's inbox.
    pub async fn tell_start_noted(&self, run: &str, text: &str) -> Result<(), String> {
        let shop = self
            .handle
            .shop()
            .ok_or_else(|| "the daemon has not started".to_owned())?;
        let id = format!("start-noted-{run}");
        WorkerClient::new(shop)
            .record_start_noted(crate::shop::root(worker_of(run)))
            .run(run)
            .text(text)
            .send(&id, LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// A run that its runner could not begin (its record cannot be opened, or an agent of an earlier run cannot be ended) ended, never
    /// begun: told to its worker, once, as the runner tells it. The person reads `why` in the inbox.
    pub async fn tell_never_began(
        &self,
        run: &str,
        ending: RunEnding,
        why: &str,
    ) -> Result<(), String> {
        self.tell_ended(run, ending, (0, 0), why, "never-began")
            .await
    }

    /// A run ended and its runner could not record that in the run's own store: told to its worker, once, as it ended. The run's own
    /// record follows when it can, and what it tells the worker then is a repeat, which the worker ignores.
    pub async fn tell_run_ended_unrecorded(
        &self,
        run: &str,
        ending: RunEnding,
        code: i32,
        signal: i32,
    ) -> Result<(), String> {
        self.tell_ended(run, ending, (code, signal), "", "unrecorded")
            .await
    }

    async fn tell_ended(
        &self,
        run: &str,
        ending: RunEnding,
        (code, signal): (i32, i32),
        why: &str,
        kind: &str,
    ) -> Result<(), String> {
        let shop = self
            .handle
            .shop()
            .ok_or_else(|| "the daemon has not started".to_owned())?;
        let id = format!("{kind}-{run}");
        WorkerClient::new(shop)
            .record_run_ended(crate::shop::root(worker_of(run)))
            .run(run)
            .ending(ending)
            .code(code)
            .signal(signal)
            .at(stamp(self.outside.clock.now()))
            .limit_until(Timestamp::UNIX_EPOCH)
            .detail(why)
            .send(&id, LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// A run ended: whoever waits for one is told.
    pub fn note_end(&self) {
        self.ended.send_modify(|n| *n += 1);
    }

    /// Tells when a run ends. Subscribe first, look at the state second, and wait third: an end in between is not missed.
    pub fn ends(&self) -> tokio::sync::watch::Receiver<u64> {
        self.ended.subscribe()
    }

    /// Gives a worker's worktree back, or keeps it; asked again, it answers the same.
    pub async fn close_tree(&self, site: tree_ports::WorkerSite) -> TreeClosed {
        let _one = self.trees.lock().await;
        self.close_tree_locked(site).await
    }

    /// The close itself, the lock of the trees held by the caller.
    async fn close_tree_locked(&self, site: tree_ports::WorkerSite) -> TreeClosed {
        let trees = self.outside.trees.clone();
        let ignored = self.outside.config.ignored_rule();
        tokio::task::spawn_blocking(move || trees.close_with(&site, &ignored))
            .await
            .unwrap_or_else(|e| {
                Err(tree_ports::TreeError::Git {
                    operation: "close".to_owned(),
                    why: e.to_string(),
                })
            })
    }

    /// Gives the worktree of a closed worker back, or keeps it, and records how that ended, with what the answer to the person needs. The
    /// record is the answer: with an end on record nobody asks git again, the reactor and the keeper alike (a kept folder is the
    /// person's, and may hold what she put there since; a removal that failed half way would answer something else the second time).
    /// When both come at once, one closes and records while the other waits, and finds the record. A record that could not be made is
    /// told in the log: the close is then made again at the next start.
    pub async fn end_tree(
        &self,
        site: tree_ports::WorkerSite,
    ) -> Result<crate::facts::TreeRecord, String> {
        use crate::facts::TreeRecord;
        use worker::domain::TreeEnd;
        let worker = site.worker.clone();
        let _one = self.trees.lock().await;
        let facts = self.facts(&worker).await.map_err(|e| e.to_string())?;
        if let Some(recorded) = facts.tree_ended {
            return Ok(recorded);
        }
        let folder = site.folder().display().to_string();
        let record = match self.close_tree_locked(site).await {
            Ok(tree_ports::Closed::Removed { .. }) => TreeRecord::of(TreeEnd::Removed),
            Ok(tree_ports::Closed::AlreadyGone { .. }) => TreeRecord::of(TreeEnd::AlreadyGone),
            Ok(tree_ports::Closed::Kept {
                folder, because, ..
            }) => {
                let mut kept = TreeRecord::of(TreeEnd::Kept);
                kept.folder = folder.display().to_string();
                match because {
                    tree_ports::KeptBecause::SmallIgnored { files } => kept.ignored = files,
                    tree_ports::KeptBecause::GitRefused { why } => kept.why = why,
                    _ => {}
                }
                kept
            }
            Err(error) => TreeRecord {
                folder,
                why: error.to_string(),
                ..TreeRecord::of(TreeEnd::Failed)
            },
        };
        if let Some(shop) = self.handle.shop() {
            let told = WorkerClient::new(shop)
                .record_tree_ended(crate::shop::root(&worker))
                .end(record.end)
                .folder(record.folder.clone())
                .ignored(record.ignored.clone())
                .why(record.why.clone())
                .send(&format!("tree-ended-{worker}"), LIMIT)
                .await;
            if let Err(why) = told {
                self.log(
                    "how the close of a worktree ended could not be recorded",
                    why,
                );
            }
        }
        Ok(record)
    }

    pub fn name(worker: &str) -> WorkerName {
        WorkerName::from(worker)
    }
}
