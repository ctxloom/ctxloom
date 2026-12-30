//! The person's door while the daemon on angzarr starts, and after: until it is there (the bus has to answer first) the interim
//! answers stand; from then on every call is the daemon's own.

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::sync::watch;
use worker_ports::{
    CallId, Cleared, Closed, DaemonStopped, Entry, EntryDetail, EntryDone, OpenWorker,
    PersonKeeper, Reply, ResumeWorker, Retitled, SendTo, Sent, SessionKeeper, Setting, Started,
    Stopped, Transcript, WatchCursor, Watched, WorkerDetail, WorkerName, WorkerRow,
};

use crate::keeper::InterimKeeper;

/// How long a call that only the daemon can answer waits for it. [inferred] The daemon serves before its bus answers, and a
/// command that finds it serving must not be told "not built" for the moments the bus takes; a bus that does not come in this
/// time is a bus that is away, and the interim answer stands.
pub const WAIT_FOR_DAEMON: Duration = Duration::from_secs(20);

pub struct Switch {
    interim: InterimKeeper,
    real: watch::Sender<Option<Arc<dyn PersonKeeper>>>,
    patience: Duration,
    /// The new core's side of the inbox, read after the old one's until the old core goes.
    sessions: Option<Arc<dyn SessionKeeper>>,
}

impl Switch {
    pub fn new(interim: InterimKeeper) -> Switch {
        Switch::waiting(interim, WAIT_FOR_DAEMON)
    }

    /// A switch whose calls wait `patience` for the daemon.
    pub fn waiting(interim: InterimKeeper, patience: Duration) -> Switch {
        Switch {
            interim,
            real: watch::channel(None).0,
            patience,
            sessions: None,
        }
    }

    /// The inbox is read from the new core's keeper too, after the old one's: `list`, `show` and `answer` at the door and nowhere deeper.
    #[must_use]
    pub fn with_sessions(mut self, sessions: Arc<dyn SessionKeeper>) -> Switch {
        self.sessions = Some(sessions);
        self
    }

    /// The daemon is there: it answers from now on, and the calls that wait for it go to it. Once.
    pub fn fill(&self, keeper: Arc<dyn PersonKeeper>) {
        self.real.send_if_modified(|real| {
            let first = real.is_none();
            if first {
                *real = Some(keeper);
            }
            first
        });
    }

    /// The daemon if it is there, else the interim answers.
    fn now(&self) -> Option<Arc<dyn PersonKeeper>> {
        self.real.borrow().clone()
    }

    /// The daemon, waited for up to the switch's patience; `None` when it did not come.
    async fn daemon(&self) -> Option<Arc<dyn PersonKeeper>> {
        let mut seen = self.real.subscribe();
        if let Ok(Ok(came)) =
            tokio::time::timeout(self.patience, seen.wait_for(Option::is_some)).await
        {
            return (*came).clone();
        }
        None
    }
}

/// Whether the old core says that it has no entry of that name: the new core is asked then.
fn is_no_such_entry(failure: &worker_ports::PersonFailure) -> bool {
    matches!(
        failure,
        worker_ports::PersonFailure::Refused(worker_ports::Refusal::NoSuchEntry { .. })
    )
}

/// Whether the old core says that it has no worker of that name: the new core is asked then.
fn is_no_such_worker(failure: &worker_ports::PersonFailure) -> bool {
    matches!(
        failure,
        worker_ports::PersonFailure::Refused(worker_ports::Refusal::NoSuchWorker { .. })
    )
}

/// A call that the daemon answers, waited for if it is not there yet, else answered by the interim keeper.
macro_rules! of_daemon {
    ($self:ident, $call:ident($($arg:expr),*)) => {
        Box::pin(async move {
            match $self.daemon().await {
                Some(real) => real.$call($($arg),*).await,
                None => $self.interim.$call($($arg),*).await,
            }
        })
    };
}

impl PersonKeeper for Switch {
    fn open_worker(&self, call: CallId, asked: OpenWorker) -> BoxFuture<'_, Reply<Started>> {
        of_daemon!(self, open_worker(call, asked))
    }

    fn resume_worker(&self, call: CallId, asked: ResumeWorker) -> BoxFuture<'_, Reply<Started>> {
        of_daemon!(self, resume_worker(call, asked))
    }

    fn send(&self, call: CallId, asked: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        of_daemon!(self, send(call, asked))
    }

    fn stop_worker(&self, call: CallId, worker: WorkerName) -> BoxFuture<'_, Reply<Stopped>> {
        of_daemon!(self, stop_worker(call, worker))
    }

    fn clear_worker(&self, call: CallId, worker: WorkerName) -> BoxFuture<'_, Reply<Cleared>> {
        of_daemon!(self, clear_worker(call, worker))
    }

    fn retitle_worker(
        &self,
        call: CallId,
        worker: WorkerName,
        title: String,
    ) -> BoxFuture<'_, Reply<Retitled>> {
        of_daemon!(self, retitle_worker(call, worker, title))
    }

    fn close_worker(&self, call: CallId, worker: WorkerName) -> BoxFuture<'_, Reply<Closed>> {
        of_daemon!(self, close_worker(call, worker))
    }

    fn close_worker_with_children(
        &self,
        call: CallId,
        worker: WorkerName,
    ) -> BoxFuture<'_, Reply<Closed>> {
        of_daemon!(self, close_worker_with_children(call, worker))
    }

    fn observe_library(
        &self,
        call: CallId,
        library: String,
        files: Vec<worker_ports::LibraryFile>,
    ) -> BoxFuture<'_, Reply<worker_ports::LibraryObserved>> {
        of_daemon!(self, observe_library(call, library, files))
    }

    fn record_library_change(
        &self,
        call: CallId,
        library: String,
        change: String,
        files: Vec<worker_ports::LibraryChange>,
    ) -> BoxFuture<'_, Reply<worker_ports::LibraryChangeRecorded>> {
        of_daemon!(self, record_library_change(call, library, change, files))
    }

    fn list_workers(&self) -> BoxFuture<'_, Reply<Vec<WorkerRow>>> {
        of_daemon!(self, list_workers())
    }

    fn show_worker(&self, worker: WorkerName) -> BoxFuture<'_, Reply<WorkerDetail>> {
        of_daemon!(self, show_worker(worker))
    }

    fn transcript(&self, worker: WorkerName) -> BoxFuture<'_, Reply<Transcript>> {
        Box::pin(async move {
            let old = match self.daemon().await {
                Some(real) => real.transcript(worker.clone()).await,
                None => self.interim.transcript(worker.clone()).await,
            };
            match (&self.sessions, old) {
                (Some(sessions), Err(failure)) if is_no_such_worker(&failure) => {
                    sessions.transcript(worker.as_str().to_owned()).await
                }
                (_, old) => old,
            }
        })
    }

    fn watch(&self, worker: WorkerName, cursor: WatchCursor) -> BoxFuture<'_, Reply<Watched>> {
        of_daemon!(self, watch(worker, cursor))
    }

    fn wait_stopped(&self, worker: WorkerName) -> BoxFuture<'_, Reply<bool>> {
        of_daemon!(self, wait_stopped(worker))
    }

    fn list_inbox(&self, ended: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        Box::pin(async move {
            let mut entries = match self.daemon().await {
                Some(real) => real.list_inbox(ended).await,
                None => self.interim.list_inbox(ended).await,
            }?;
            if let Some(sessions) = &self.sessions {
                entries.extend(sessions.list_inbox(ended).await?);
            }
            Ok(entries)
        })
    }

    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        Box::pin(async move {
            let old = match self.daemon().await {
                Some(real) => real.show_entry(name.clone()).await,
                None => self.interim.show_entry(name.clone()).await,
            };
            match (&self.sessions, old) {
                (Some(sessions), Err(failure)) if is_no_such_entry(&failure) => {
                    sessions.show_entry(name).await
                }
                (_, old) => old,
            }
        })
    }

    fn answer_entry(
        &self,
        call: CallId,
        name: String,
        answer: String,
    ) -> BoxFuture<'_, Reply<EntryDone>> {
        Box::pin(async move {
            let old = match self.daemon().await {
                Some(real) => {
                    real.answer_entry(call.clone(), name.clone(), answer.clone())
                        .await
                }
                None => {
                    self.interim
                        .answer_entry(call.clone(), name.clone(), answer.clone())
                        .await
                }
            };
            match (&self.sessions, old) {
                (Some(sessions), Err(failure)) if is_no_such_entry(&failure) => {
                    sessions.answer_entry(call, name, answer).await
                }
                (_, old) => old,
            }
        })
    }

    fn resend_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        of_daemon!(self, resend_entry(call, name))
    }

    fn dismiss_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        of_daemon!(self, dismiss_entry(call, name))
    }

    fn stop_daemon(&self, call: CallId, with_agents: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        Box::pin(async move {
            let mut stopped = match self.daemon().await {
                Some(real) => real.stop_daemon(call.clone(), with_agents).await,
                None => self.interim.stop_daemon(call.clone(), with_agents).await,
            }?;
            // The runs of the new core are counted and, with the agents, ended through their sessions: at the door, beside the old core's.
            if let Some(sessions) = &self.sessions {
                let new = sessions.stop_all(call, with_agents).await?;
                stopped.ended += new.ended;
                stopped.running += new.running;
            }
            Ok(stopped)
        })
    }

    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>> {
        // What the interim keeper reads is the daemon's own answer too: no call waits for it.
        Box::pin(async move {
            match self.now() {
                Some(real) => real.settings().await,
                None => self.interim.settings().await,
            }
        })
    }
}

#[cfg(test)]
#[path = "switch.test.rs"]
mod tests;
