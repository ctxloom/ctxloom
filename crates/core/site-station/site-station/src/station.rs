//! The station's life, one tick at a time. A tick is one look at the clock
//! and at what the ports say, so a test moves a fake clock between ticks and
//! forces each exit without sleeping.

use std::time::Duration;

use run_ports::renew_every;

use crate::endpoint::{EndpointFile, EndpointRecord};
use crate::error::StationError;

/// What the daemon's attach gave the station: its epoch, and how long the
/// attachment lasts without a renewal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub epoch: u32,
    pub ttl_seconds: u32,
}

/// The station's calls to the daemon. S7's is credentialed with the holder
/// bearer and exchanges the bootstrap; [`UnadmittedLink`] stands until then.
pub trait Link {
    /// Exchange the bootstrap for the attachment.
    fn attach(&mut self) -> Result<Attachment, StationError>;
    /// Say the station is alive. [`StationError::Superseded`] when the
    /// daemon refuses the epoch as stale; any other error is a failed call,
    /// tried again at the next renewal.
    fn renew(&mut self, attachment: &Attachment) -> Result<(), StationError>;
    /// The clean exit: the attachment is let go.
    fn release(&mut self, attachment: &Attachment);
}

/// The stub that stands until the gate admits a station (S7): every attach is
/// refused.
pub struct UnadmittedLink;

impl Link for UnadmittedLink {
    fn attach(&mut self) -> Result<Attachment, StationError> {
        Err(StationError::Unadmitted)
    }

    fn renew(&mut self, _: &Attachment) -> Result<(), StationError> {
        Err(StationError::Unadmitted)
    }

    fn release(&mut self, _: &Attachment) {}
}

/// The station's monotonic clock: the process's `Instant`, a test's a fake.
pub trait Clock {
    fn now(&self) -> Duration;
}

/// Whether anything is using the station: a client connected, or work in
/// hand (a fronted run, an owed item). The root's reads its listener and its
/// duties; a test's is a flag.
pub trait Usage {
    fn in_use(&self) -> bool;
}

/// How the station is run.
#[derive(Clone, Debug)]
pub struct Config {
    /// How long it stays with nothing using it (about 15 minutes).
    pub idle_after: Duration,
    /// The loopback address its listener is bound to.
    pub endpoint: EndpointRecord,
}

/// Why the station ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Nothing used it for the idle bound: its attachment was released.
    Idle,
    /// It was asked to stop: its attachment was released.
    Stopped,
    /// It could not go on. Nothing is released for a refused or lost
    /// attachment: the daemon holds none for it.
    Failed(StationError),
}

/// How long the station goes unheard before it stops itself: two thirds of the attachment's
/// time. The daemon lapses a holder a full time after it received the last renewal, which is
/// earlier than the station heard its answer, so stopping at the whole time could overlap the
/// daemon's lapse (and a successor's attach): two thirds leaves the margin of a renewal's
/// cadence (a third) and its round trip.
fn self_stop_after(ttl_seconds: u32) -> Duration {
    Duration::from_secs(u64::from(ttl_seconds)) * 2 / 3
}

enum State {
    Detached,
    Attached {
        attachment: Attachment,
        last_renewed: Duration,
        last_heard: Duration,
        last_used: Duration,
    },
}

/// The station.
pub struct Station<L, E, C, U> {
    link: L,
    endpoint: E,
    clock: C,
    usage: U,
    config: Config,
    state: State,
}

impl<L: Link, E: EndpointFile, C: Clock, U: Usage> Station<L, E, C, U> {
    pub fn new(link: L, endpoint: E, clock: C, usage: U, config: Config) -> Station<L, E, C, U> {
        Station {
            link,
            endpoint,
            clock,
            usage,
            config,
            state: State::Detached,
        }
    }

    /// The attachment it holds now.
    pub fn attachment(&self) -> Option<&Attachment> {
        match &self.state {
            State::Attached { attachment, .. } => Some(attachment),
            State::Detached => None,
        }
    }

    /// One look. `stop` says it was asked to stop. None while it goes on.
    /// Attaching comes first and publishes the endpoint only once attached,
    /// so no hook finds a station the daemon does not hold.
    pub fn tick(&mut self, stop: bool) -> Option<Exit> {
        let now = self.clock.now();
        match std::mem::replace(&mut self.state, State::Detached) {
            State::Detached if stop => Some(Exit::Stopped),
            State::Detached => self.attach(now),
            State::Attached {
                attachment,
                last_renewed,
                last_heard,
                last_used,
            } => {
                let last_used = if self.usage.in_use() { now } else { last_used };
                if stop {
                    return Some(self.leave(&attachment, Exit::Stopped));
                }
                if now.saturating_sub(last_used) >= self.config.idle_after {
                    return Some(self.leave(&attachment, Exit::Idle));
                }
                self.renew(attachment, (last_renewed, last_heard, last_used), now)
            }
        }
    }

    fn attach(&mut self, now: Duration) -> Option<Exit> {
        let attachment = match self.link.attach() {
            Ok(attachment) => attachment,
            Err(refused) => return Some(Exit::Failed(refused)),
        };
        if let Err(reason) = self.endpoint.publish(&self.config.endpoint) {
            self.link.release(&attachment);
            return Some(Exit::Failed(StationError::EndpointUnpublished { reason }));
        }
        self.state = State::Attached {
            attachment,
            last_renewed: now,
            last_heard: now,
            last_used: now,
        };
        None
    }

    /// Renew when a third of the attachment's time has passed since the last
    /// renewal. A stale epoch ends the station; a failed call is tried again
    /// next cadence, until two thirds of the attachment's time have gone unheard.
    fn renew(
        &mut self,
        attachment: Attachment,
        (last_renewed, last_heard, last_used): (Duration, Duration, Duration),
        now: Duration,
    ) -> Option<Exit> {
        let (mut renewed, mut heard) = (last_renewed, last_heard);
        if now.saturating_sub(last_renewed) >= renew_every(attachment.ttl_seconds) {
            match self.link.renew(&attachment) {
                Ok(()) => (renewed, heard) = (now, now),
                Err(stale @ StationError::Superseded { .. }) => {
                    self.endpoint.retract();
                    return Some(Exit::Failed(stale));
                }
                Err(_) => renewed = now,
            }
        }
        let silent = now.saturating_sub(heard);
        if silent >= self_stop_after(attachment.ttl_seconds) {
            self.endpoint.retract();
            return Some(Exit::Failed(StationError::Lost {
                seconds: silent.as_secs(),
            }));
        }
        self.state = State::Attached {
            attachment,
            last_renewed: renewed,
            last_heard: heard,
            last_used,
        };
        None
    }

    /// A clean exit: the endpoint taken away, the attachment let go.
    fn leave(&mut self, attachment: &Attachment, exit: Exit) -> Exit {
        self.endpoint.retract();
        self.link.release(attachment);
        exit
    }
}

#[cfg(test)]
#[path = "station.test.rs"]
mod tests;
