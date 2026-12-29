//! The daemon's side of the person's commands, as far as the daemon is built: the settings it reads, the roles it admits, and the
//! answers that are true without the bus. `[inferred]` It is the placeholder of the keeper that the daemon on angzarr
//! fills (`worker_ports::PersonKeeper`); every call that needs the bus fails as `NoBus`: the client does not repeat it.
//!
//! - `settings` reads `config.json` of the data directory, strictly (`worker-config`), and names value and source.
//! - `open_worker` finds that nothing opens yet. The roles are the `agents:` of the library of the folder, which only the daemon that
//!   has its bus reads: a role is judged there, and never by a file of the data directory (no such file is a role).
//! - What the bus holds (workers, their messages, the inbox, the agents that run) cannot be told without it: every such call fails, saying
//!   that the daemon has no bus yet (`PersonFailure::NoBus`), and never answers "no workers" for workers that may exist.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use file_system::Fs;
use futures::future::BoxFuture;
use worker_config::{read_settings, Settings};
use worker_ports::{
    CallId, Cleared, Closed, DaemonStopped, DoorError, Entry, EntryDetail, EntryDone, OpenWorker,
    PersonFailure, PersonKeeper, Refusal, Reply, ResumeWorker, SendTo, Sent, Setting, Started,
    Stopped, Transcript, WorkerDetail, WorkerName, WorkerRow,
};

pub struct InterimKeeper {
    fs: Arc<dyn Fs>,
    data: PathBuf,
}

impl InterimKeeper {
    pub fn new(fs: Arc<dyn Fs>, data: &Path) -> Self {
        Self {
            fs,
            data: data.to_owned(),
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

/// The one answer that is true of everything the bus holds, while the bus has not answered.
fn no_bus() -> PersonFailure {
    PersonFailure::NoBus(DoorError::new(
        "the daemon has no bus yet: the workers, their messages and their inbox are kept through it, so nothing of them can be told or done now",
    ))
}

fn ready<T: Send + 'static>(reply: Reply<T>) -> BoxFuture<'static, Reply<T>> {
    Box::pin(std::future::ready(reply))
}

impl PersonKeeper for InterimKeeper {
    fn open_worker(&self, _: CallId, _: OpenWorker) -> BoxFuture<'_, Reply<Started>> {
        // What is true without the bus is told: a settings file that is wrong is refused by its key, as everywhere. Nothing opens yet.
        let reply = self
            .settings_now()
            .map_err(PersonFailure::from)
            .and_then(|_| Err(no_bus()));
        ready(reply)
    }

    fn resume_worker(&self, _: CallId, _: ResumeWorker) -> BoxFuture<'_, Reply<Started>> {
        ready(Err(no_bus()))
    }

    fn send(&self, _: CallId, _: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        ready(Err(no_bus()))
    }

    fn stop_worker(&self, _: CallId, _: WorkerName) -> BoxFuture<'_, Reply<Stopped>> {
        ready(Err(no_bus()))
    }

    fn clear_worker(&self, _: CallId, _: WorkerName) -> BoxFuture<'_, Reply<Cleared>> {
        ready(Err(no_bus()))
    }

    fn close_worker(&self, _: CallId, _: WorkerName) -> BoxFuture<'_, Reply<Closed>> {
        ready(Err(no_bus()))
    }

    fn close_worker_with_children(&self, _: CallId, _: WorkerName) -> BoxFuture<'_, Reply<Closed>> {
        ready(Err(no_bus()))
    }

    fn observe_library(
        &self,
        _: CallId,
        _: String,
        _: Vec<worker_ports::LibraryFile>,
    ) -> BoxFuture<'_, Reply<worker_ports::LibraryObserved>> {
        ready(Err(no_bus()))
    }

    fn record_library_change(
        &self,
        _: CallId,
        _: String,
        _: String,
        _: Vec<worker_ports::LibraryChange>,
    ) -> BoxFuture<'_, Reply<worker_ports::LibraryChangeRecorded>> {
        ready(Err(no_bus()))
    }

    fn list_workers(&self) -> BoxFuture<'_, Reply<Vec<WorkerRow>>> {
        ready(Err(no_bus()))
    }

    fn show_worker(&self, _: WorkerName) -> BoxFuture<'_, Reply<WorkerDetail>> {
        ready(Err(no_bus()))
    }

    fn transcript(&self, _: WorkerName) -> BoxFuture<'_, Reply<Transcript>> {
        ready(Err(no_bus()))
    }

    fn wait_stopped(&self, _: WorkerName) -> BoxFuture<'_, Reply<bool>> {
        ready(Err(no_bus()))
    }

    fn list_inbox(&self, _: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        ready(Err(no_bus()))
    }

    fn show_entry(&self, _: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        ready(Err(no_bus()))
    }

    fn answer_entry(&self, _: CallId, _: String, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        ready(Err(no_bus()))
    }

    fn resend_entry(&self, _: CallId, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        ready(Err(no_bus()))
    }

    fn dismiss_entry(&self, _: CallId, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        ready(Err(no_bus()))
    }

    fn stop_daemon(&self, _: CallId, _: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        // Agents may run (they outlive a daemon that was restarted), and the bus is what tells which: "none" would not be true.
        ready(Err(no_bus()))
    }

    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>> {
        ready(
            self.settings_now()
                .map(|s| s.listing())
                .map_err(PersonFailure::from),
        )
    }
}

#[cfg(test)]
#[path = "keeper.test.rs"]
mod tests;
