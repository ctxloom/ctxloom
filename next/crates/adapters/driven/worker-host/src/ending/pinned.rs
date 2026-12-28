//! One process, held fast by its descriptor: the way a program that is kept (not an agent's tree) is found again and
//! signalled. The number alone never names it; the number and the start time do, and once held, every signal goes through
//! the descriptor, so it reaches that process or none, however the number is used meanwhile.

use std::sync::Arc;

use file_system::Fs;
use worker_ports::{CannotEnd, Process};

use super::{real, Bound, Kernel, Machine, Member, Signal};

/// A process that was held when its number and start time were both as named.
pub struct Pinned {
    machine: Machine<real::Linux>,
    member: Member<<real::Linux as Kernel>::Handle>,
}

impl Pinned {
    /// Holds the process `who` names. `None`: no process has that number, it has exited, or the number is another
    /// process's now (another start time).
    pub fn open(fs: Arc<dyn Fs>, who: &Process) -> Result<Option<Pinned>, CannotEnd> {
        let machine = Machine::over(real::Linux::new(fs));
        match machine.bind(who.pid, &who.started)? {
            Bound::Held(member, _) => Ok(Some(Pinned { machine, member })),
            Bound::Gone | Bound::Another => Ok(None),
        }
    }

    pub fn pid(&self) -> u32 {
        self.member.pid
    }

    /// Asks it to end (SIGTERM). `false`: it is gone, and nothing else was signalled.
    pub fn terminate(&self) -> Result<bool, CannotEnd> {
        self.send(Signal::Stop)
    }

    /// Makes it end (SIGKILL). `false`: it is gone, and nothing else was signalled.
    pub fn kill(&self) -> Result<bool, CannotEnd> {
        self.send(Signal::Kill)
    }

    fn send(&self, signal: Signal) -> Result<bool, CannotEnd> {
        self.machine
            .kernel
            .signal(&self.member.handle, signal)
            .map_err(|e| super::cannot(self.member.pid, e))
    }
}
