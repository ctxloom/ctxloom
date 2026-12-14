//! The station's life, one tick at a time. A tick is one look at the clock
//! and at what the ports say, so a test moves a fake clock between ticks and
//! forces each exit without sleeping.

use std::time::Duration;

use crate::endpoint::{EndpointFile, EndpointRecord};
use crate::error::StationError;

/// The station's calls to the daemon. S7's is credentialed with the holder
/// bearer and exchanges the bootstrap; [`UnadmittedLink`] stands until then.
/// Nothing here says the station is alive: the site's lock does, and the
/// connection the daemon holds to the station.
pub trait Link {
    /// Exchange the bootstrap for the attachment.
    fn attach(&mut self) -> Result<(), StationError>;
    /// The clean exit: the attachment is let go.
    fn release(&mut self);
}

/// The stub that stands until the gate admits a station (S7): every attach is
/// refused.
pub struct UnadmittedLink;

impl Link for UnadmittedLink {
    fn attach(&mut self) -> Result<(), StationError> {
        Err(StationError::Unadmitted)
    }

    fn release(&mut self) {}
}

/// The site's one-station lock: taken for the station's life, freed by the
/// kernel when the holder dies. Which process is a site's station is decided
/// here and nowhere else; the daemon's record of the attachment follows it.
pub trait SiteLock {
    /// Take the lock at once or not at all: [`StationError::SiteHeld`] while
    /// another holds it.
    fn take(&mut self) -> Result<(), StationError>;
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
    /// It could not go on. Nothing is released for a refused attach: the
    /// daemon holds none for it.
    Failed(StationError),
}

enum State {
    Detached,
    Attached { last_used: Duration },
}

/// The station.
pub struct Station<K, L, E, C, U> {
    lock: K,
    link: L,
    endpoint: E,
    clock: C,
    usage: U,
    config: Config,
    state: State,
}

impl<K: SiteLock, L: Link, E: EndpointFile, C: Clock, U: Usage> Station<K, L, E, C, U> {
    pub fn new(
        lock: K,
        link: L,
        endpoint: E,
        clock: C,
        usage: U,
        config: Config,
    ) -> Station<K, L, E, C, U> {
        Station {
            lock,
            link,
            endpoint,
            clock,
            usage,
            config,
            state: State::Detached,
        }
    }

    /// Whether it holds the attachment now.
    pub fn attached(&self) -> bool {
        matches!(self.state, State::Attached { .. })
    }

    /// One look. `stop` says it was asked to stop. None while it goes on.
    /// The site's lock comes first, then the attach; the endpoint is
    /// published only once attached, so no hook finds a station the daemon
    /// does not hold. A station never gives up the role on silence: only its
    /// death, or its own exit, frees the site.
    pub fn tick(&mut self, stop: bool) -> Option<Exit> {
        let now = self.clock.now();
        match std::mem::replace(&mut self.state, State::Detached) {
            State::Detached if stop => Some(Exit::Stopped),
            State::Detached => self.attach(now),
            State::Attached { last_used } => {
                let last_used = if self.usage.in_use() { now } else { last_used };
                if stop {
                    return Some(self.leave(Exit::Stopped));
                }
                if now.saturating_sub(last_used) >= self.config.idle_after {
                    return Some(self.leave(Exit::Idle));
                }
                self.state = State::Attached { last_used };
                None
            }
        }
    }

    fn attach(&mut self, now: Duration) -> Option<Exit> {
        if let Err(held) = self.lock.take() {
            return Some(Exit::Failed(held));
        }
        if let Err(refused) = self.link.attach() {
            return Some(Exit::Failed(refused));
        }
        if let Err(reason) = self.endpoint.publish(&self.config.endpoint) {
            self.link.release();
            return Some(Exit::Failed(StationError::EndpointUnpublished { reason }));
        }
        self.state = State::Attached { last_used: now };
        None
    }

    /// A clean exit: the endpoint taken away, the attachment let go.
    fn leave(&mut self, exit: Exit) -> Exit {
        self.endpoint.retract();
        self.link.release();
        exit
    }
}

#[cfg(test)]
#[path = "station.test.rs"]
mod tests;
