//! The person's door while the daemon on angzarr starts, and after: until it is there (the bus has to answer first) the interim
//! answers stand; from then on every call is the daemon's own.

use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use seat_ports::{
    CallId, Closed, DaemonStopped, Entry, EntryDetail, EntryDone, OpenSeat, PersonKeeper, Reply,
    ResumeSeat, SeatDetail, SeatName, SeatRow, SendTo, Sent, Setting, Started, Turn,
};

use crate::keeper::InterimKeeper;

pub struct Switch {
    interim: InterimKeeper,
    real: OnceLock<Arc<dyn PersonKeeper>>,
}

impl Switch {
    pub fn new(interim: InterimKeeper) -> Switch {
        Switch {
            interim,
            real: OnceLock::new(),
        }
    }

    /// The daemon is there: it answers from now on. Once.
    pub fn fill(&self, keeper: Arc<dyn PersonKeeper>) {
        let _ = self.real.set(keeper);
    }

    fn keeper(&self) -> &dyn PersonKeeper {
        match self.real.get() {
            Some(real) => real.as_ref(),
            None => &self.interim,
        }
    }
}

impl PersonKeeper for Switch {
    fn open_seat(&self, call: CallId, asked: OpenSeat) -> BoxFuture<'_, Reply<Started>> {
        self.keeper().open_seat(call, asked)
    }

    fn resume_seat(&self, call: CallId, asked: ResumeSeat) -> BoxFuture<'_, Reply<Started>> {
        self.keeper().resume_seat(call, asked)
    }

    fn send(&self, call: CallId, asked: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        self.keeper().send(call, asked)
    }

    fn stop_seat(&self, call: CallId, seat: SeatName) -> BoxFuture<'_, Reply<()>> {
        self.keeper().stop_seat(call, seat)
    }

    fn close_seat(&self, call: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Closed>> {
        self.keeper().close_seat(call, seat)
    }

    fn list_seats(&self) -> BoxFuture<'_, Reply<Vec<SeatRow>>> {
        self.keeper().list_seats()
    }

    fn show_seat(&self, seat: SeatName) -> BoxFuture<'_, Reply<SeatDetail>> {
        self.keeper().show_seat(seat)
    }

    fn transcript(&self, seat: SeatName) -> BoxFuture<'_, Reply<Vec<Turn>>> {
        self.keeper().transcript(seat)
    }

    fn wait_stopped(&self, seat: SeatName) -> BoxFuture<'_, Reply<bool>> {
        self.keeper().wait_stopped(seat)
    }

    fn list_inbox(&self) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        self.keeper().list_inbox()
    }

    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        self.keeper().show_entry(name)
    }

    fn answer_entry(
        &self,
        call: CallId,
        name: String,
        answer: String,
    ) -> BoxFuture<'_, Reply<EntryDone>> {
        self.keeper().answer_entry(call, name, answer)
    }

    fn resend_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        self.keeper().resend_entry(call, name)
    }

    fn dismiss_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        self.keeper().dismiss_entry(call, name)
    }

    fn stop_daemon(&self, call: CallId, with_agents: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        self.keeper().stop_daemon(call, with_agents)
    }

    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>> {
        self.keeper().settings()
    }
}
