//! The person's door: what the person asks of the daemon, answered from the new core and nothing else.
//!
//! - The inbox (`list`, `show`, `answer`), the transcript and the stop of the daemon are the sessions' keeper's own: what the runs of
//!   the new core have asked or said, and the runs that a stop counts and ends. The inbox holds permissions: what an agent asks of its
//!   person.
//! - The settings are read from `config.json` of the data directory, strictly (`worker-config`), naming value and source.
//! - A library's changes are recorded by the new core ([`LibraryHistory`]).
//! - The workers are served by the workers' door. What the person's door was asked for them once is answered as what is true now: the
//!   list is empty, and no worker of this door's by any name exists. Opening is not this door's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use file_system::Fs;
use futures::future::BoxFuture;
use worker_config::{read_settings, Settings};
use worker_ports::{
    CallId, Cleared, Closed, DaemonStopped, DoorError, Entry, EntryDetail, EntryDone,
    LibraryChange, LibraryChangeRecorded, LibraryFile, LibraryObserved, OpenWorker, PersonFailure,
    PersonKeeper, Refusal, Reply, ResumeWorker, SendTo, Sent, SessionKeeper, Setting, Started,
    Stopped, Transcript, WorkerDetail, WorkerName, WorkerRow,
};

/// What records the changes to a library: the new core.
pub trait LibraryHistory: Send + Sync {
    fn observe(
        &self,
        call: String,
        library: String,
        files: Vec<LibraryFile>,
    ) -> BoxFuture<'_, Result<LibraryObserved, String>>;

    fn record(
        &self,
        library: String,
        change: String,
        files: Vec<LibraryChange>,
    ) -> BoxFuture<'_, Result<LibraryChangeRecorded, String>>;
}

impl LibraryHistory for daemon_node::new_core::Libraries {
    fn observe(
        &self,
        call: String,
        library: String,
        files: Vec<LibraryFile>,
    ) -> BoxFuture<'_, Result<LibraryObserved, String>> {
        Box::pin(async move {
            daemon_node::new_core::Libraries::observe(self, &call, &library, files).await
        })
    }

    fn record(
        &self,
        library: String,
        change: String,
        files: Vec<LibraryChange>,
    ) -> BoxFuture<'_, Result<LibraryChangeRecorded, String>> {
        Box::pin(async move {
            daemon_node::new_core::Libraries::record(self, &library, &change, files).await
        })
    }
}

pub struct PersonDoor {
    fs: Arc<dyn Fs>,
    data: PathBuf,
    sessions: Arc<dyn SessionKeeper>,
    libraries: Arc<dyn LibraryHistory>,
}

impl PersonDoor {
    pub fn new(
        fs: Arc<dyn Fs>,
        data: &Path,
        sessions: Arc<dyn SessionKeeper>,
        libraries: Arc<dyn LibraryHistory>,
    ) -> Self {
        Self {
            fs,
            data: data.to_owned(),
            sessions,
            libraries,
        }
    }

    fn settings_now(&self) -> Result<Settings, Refusal> {
        read_settings(self.fs.as_ref(), &self.data).map_err(|e| {
            let (file, key, allowed) = e.parts();
            Refusal::ConfigInvalid {
                file: file.to_owned(),
                key: key.to_owned(),
                allowed,
                problem: e.code().to_owned(),
            }
        })
    }
}

fn no_such_worker<T: Send + 'static>(worker: &WorkerName) -> BoxFuture<'static, Reply<T>> {
    let refusal = Refusal::NoSuchWorker {
        worker: worker.to_string(),
    };
    Box::pin(std::future::ready(Err(PersonFailure::Refused(refusal))))
}

fn not_here<T: Send + 'static>(what: &'static str) -> BoxFuture<'static, Reply<T>> {
    Box::pin(std::future::ready(Err(PersonFailure::NotBuilt(
        DoorError::new(what),
    ))))
}

fn unavailable(why: String) -> PersonFailure {
    PersonFailure::Unavailable(DoorError::new(why))
}

impl PersonKeeper for PersonDoor {
    fn open_worker(&self, _: CallId, _: OpenWorker) -> BoxFuture<'_, Reply<Started>> {
        not_here("workers are opened at the workers' door")
    }

    fn resume_worker(&self, _: CallId, asked: ResumeWorker) -> BoxFuture<'_, Reply<Started>> {
        no_such_worker(&asked.worker)
    }

    fn send(&self, _: CallId, asked: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        no_such_worker(&asked.worker)
    }

    fn stop_worker(&self, _: CallId, worker: WorkerName) -> BoxFuture<'_, Reply<Stopped>> {
        no_such_worker(&worker)
    }

    fn clear_worker(&self, _: CallId, worker: WorkerName) -> BoxFuture<'_, Reply<Cleared>> {
        no_such_worker(&worker)
    }

    fn close_worker(&self, _: CallId, worker: WorkerName) -> BoxFuture<'_, Reply<Closed>> {
        no_such_worker(&worker)
    }

    fn close_worker_with_children(
        &self,
        _: CallId,
        worker: WorkerName,
    ) -> BoxFuture<'_, Reply<Closed>> {
        no_such_worker(&worker)
    }

    fn observe_library(
        &self,
        call: CallId,
        library: String,
        files: Vec<LibraryFile>,
    ) -> BoxFuture<'_, Reply<LibraryObserved>> {
        Box::pin(async move {
            self.libraries
                .observe(call.to_string(), library, files)
                .await
                .map_err(unavailable)
        })
    }

    fn record_library_change(
        &self,
        _: CallId,
        library: String,
        change: String,
        files: Vec<LibraryChange>,
    ) -> BoxFuture<'_, Reply<LibraryChangeRecorded>> {
        Box::pin(async move {
            self.libraries
                .record(library, change, files)
                .await
                .map_err(unavailable)
        })
    }

    fn list_workers(&self) -> BoxFuture<'_, Reply<Vec<WorkerRow>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn show_worker(&self, worker: WorkerName) -> BoxFuture<'_, Reply<WorkerDetail>> {
        no_such_worker(&worker)
    }

    fn transcript(&self, worker: WorkerName) -> BoxFuture<'_, Reply<Transcript>> {
        self.sessions.transcript(worker.as_str().to_owned())
    }

    fn wait_stopped(&self, worker: WorkerName) -> BoxFuture<'_, Reply<bool>> {
        no_such_worker(&worker)
    }

    fn list_inbox(&self, ended: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        self.sessions.list_inbox(ended)
    }

    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        self.sessions.show_entry(name)
    }

    fn answer_entry(
        &self,
        call: CallId,
        name: String,
        answer: String,
    ) -> BoxFuture<'_, Reply<EntryDone>> {
        self.sessions.answer_entry(call, name, answer)
    }

    fn resend_entry(&self, _: CallId, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        not_here("an entry of the inbox is not resent")
    }

    fn dismiss_entry(&self, _: CallId, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        not_here("an entry of the inbox is not dismissed")
    }

    fn stop_daemon(&self, call: CallId, with_agents: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        self.sessions.stop_all(call, with_agents)
    }

    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>> {
        Box::pin(std::future::ready(
            self.settings_now()
                .map(|s| s.listing())
                .map_err(PersonFailure::from),
        ))
    }
}

#[cfg(test)]
#[path = "keeper.test.rs"]
mod tests;
