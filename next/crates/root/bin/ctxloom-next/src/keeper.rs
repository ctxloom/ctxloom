//! The daemon's side of the person's commands, as far as the daemon is built: the settings it reads, the roles it admits, and the
//! answers that are true while no seat can exist yet. `[inferred]` It is the placeholder of the keeper that the daemon on angzarr
//! fills (`seat_ports::PersonKeeper`); the one call that cannot be answered, the opening of a seat, is "not built": the client does not repeat it.
//!
//! - `settings` reads `config.json` of the data directory, strictly (`seat-config`), and names value and source.
//! - `open_seat` judges the role as the real one will: no such role (naming the roles there are), a fault in its file, a
//!   container, prompts off. A role that passes cannot be opened yet.
//! - There are no seats and no inbox entries yet, so a list is empty and a name is no seat's, which is true; and no agent runs,
//!   so a stop of the daemon ends none and finds none.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use coded_diagnostic::Diagnostic;
use file_system::Fs;
use futures::future::BoxFuture;
use seat_config::{admit_role, read_settings, Settings};
use seat_ports::{
    CallId, Cleared, Closed, DaemonStopped, DoorError, Entry, EntryDetail, EntryDone, OpenSeat,
    PersonFailure, PersonKeeper, Refusal, Reply, ResumeSeat, SeatDetail, SeatName, SeatRow, SendTo,
    Sent, Setting, Started, Stopped, Transcript,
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

fn no_seat(seat: &SeatName) -> PersonFailure {
    Refusal::NoSuchSeat {
        seat: seat.to_string(),
    }
    .into()
}

fn no_entry(name: &str) -> PersonFailure {
    Refusal::NoSuchEntry {
        entry: name.to_owned(),
    }
    .into()
}

fn ready<T: Send + 'static>(reply: Reply<T>) -> BoxFuture<'static, Reply<T>> {
    Box::pin(std::future::ready(reply))
}

impl PersonKeeper for InterimKeeper {
    fn open_seat(&self, _: CallId, asked: OpenSeat) -> BoxFuture<'_, Reply<Started>> {
        let reply = self
            .settings_now()
            .and_then(|settings| admit_role(self.fs.as_ref(), &self.data, &asked.role, &settings))
            .map_err(PersonFailure::from)
            .and_then(|_| {
                Err(PersonFailure::NotBuilt(DoorError::new(
                    "the daemon cannot open seats yet",
                )))
            });
        ready(reply)
    }

    fn resume_seat(&self, _: CallId, asked: ResumeSeat) -> BoxFuture<'_, Reply<Started>> {
        ready(Err(no_seat(&asked.seat)))
    }

    fn send(&self, _: CallId, asked: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        ready(Err(no_seat(&asked.seat)))
    }

    fn stop_seat(&self, _: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Stopped>> {
        ready(Err(no_seat(&seat)))
    }

    fn clear_seat(&self, _: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Cleared>> {
        ready(Err(no_seat(&seat)))
    }

    fn close_seat(&self, _: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Closed>> {
        ready(Err(no_seat(&seat)))
    }

    fn close_seat_with_children(&self, _: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Closed>> {
        ready(Err(no_seat(&seat)))
    }

    fn list_seats(&self) -> BoxFuture<'_, Reply<Vec<SeatRow>>> {
        ready(Ok(Vec::new()))
    }

    fn show_seat(&self, seat: SeatName) -> BoxFuture<'_, Reply<SeatDetail>> {
        ready(Err(no_seat(&seat)))
    }

    fn transcript(&self, seat: SeatName) -> BoxFuture<'_, Reply<Transcript>> {
        ready(Err(no_seat(&seat)))
    }

    fn wait_stopped(&self, seat: SeatName) -> BoxFuture<'_, Reply<bool>> {
        ready(Err(no_seat(&seat)))
    }

    fn list_inbox(&self, _: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        ready(Ok(Vec::new()))
    }

    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        ready(Err(no_entry(&name)))
    }

    fn answer_entry(&self, _: CallId, name: String, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        ready(Err(no_entry(&name)))
    }

    fn resend_entry(&self, _: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        ready(Err(no_entry(&name)))
    }

    fn dismiss_entry(&self, _: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        ready(Err(no_entry(&name)))
    }

    fn stop_daemon(&self, _: CallId, _: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        // No agent can have been started yet.
        ready(Ok(DaemonStopped {
            ended: 0,
            running: 0,
        }))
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
