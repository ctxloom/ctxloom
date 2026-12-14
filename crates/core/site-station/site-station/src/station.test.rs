//! The station's every exit, forced by moving a fake clock between ticks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::{Clock, Config, EndpointFile, EndpointRecord, Exit, Link, SiteLock, Station, Usage};
use crate::error::StationError;
use crate::UnadmittedLink;

/// A clock the test moves, shared with the station.
#[derive(Clone, Default)]
struct Moved(Rc<Cell<Duration>>);

impl Clock for Moved {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

impl Moved {
    fn by(&self, seconds: u64) {
        self.0.set(self.0.get() + Duration::from_secs(seconds));
    }
}

/// What the link was asked.
#[derive(Default)]
struct Calls {
    attaches: u32,
    released: u32,
}

#[derive(Clone, Default)]
struct Daemon(Rc<RefCell<Calls>>);

impl Link for Daemon {
    fn attach(&mut self) -> Result<(), StationError> {
        self.0.borrow_mut().attaches += 1;
        Ok(())
    }

    fn release(&mut self) {
        self.0.borrow_mut().released += 1;
    }
}

/// An endpoint file in a cell: what it holds, and whether publishing fails.
#[derive(Clone, Default)]
struct File {
    held: Rc<RefCell<Option<EndpointRecord>>>,
    refuses: bool,
}

impl EndpointFile for File {
    fn publish(&mut self, record: &EndpointRecord) -> Result<(), String> {
        if self.refuses {
            return Err("no such directory".to_string());
        }
        *self.held.borrow_mut() = Some(record.clone());
        Ok(())
    }

    fn retract(&mut self) {
        *self.held.borrow_mut() = None;
    }
}

#[derive(Clone, Default)]
struct Busy(Rc<Cell<bool>>);

impl Usage for Busy {
    fn in_use(&self) -> bool {
        self.0.get()
    }
}

struct World {
    station: Station<Taken, Daemon, File, Moved, Busy>,
    clock: Moved,
    daemon: Daemon,
    file: File,
    busy: Busy,
}

fn world_over(daemon: Daemon, file: File) -> World {
    let (clock, busy) = (Moved::default(), Busy::default());
    World {
        station: Station::new(
            Taken::default(),
            daemon.clone(),
            file.clone(),
            clock.clone(),
            busy.clone(),
            Config {
                idle_after: Duration::from_secs(900),
                endpoint: EndpointRecord::loopback(40123),
            },
        ),
        clock,
        daemon,
        file,
        busy,
    }
}

fn world() -> World {
    world_over(Daemon::default(), File::default())
}

/// The first tick attaches and only then publishes the endpoint: a station the daemon does not
/// hold is never found.
#[test]
fn the_first_tick_attaches_and_then_publishes_its_endpoint() {
    let mut w = world();
    assert_eq!(
        *w.file.held.borrow(),
        None,
        "nothing is published before the attach"
    );
    assert_eq!(w.station.tick(false), None);
    assert_eq!(w.daemon.0.borrow().attaches, 1);
    assert_eq!(*w.file.held.borrow(), Some(EndpointRecord::loopback(40123)));
    assert!(w.station.attached());
}

/// A refused attach ends the station before it publishes anything, and releases nothing.
#[test]
fn a_refused_attach_exits_with_its_reason_and_publishes_nothing() {
    let file = File::default();
    let (clock, busy) = (Moved::default(), Busy::default());
    let mut station = Station::new(
        Taken::default(),
        UnadmittedLink,
        file.clone(),
        clock,
        busy,
        Config {
            idle_after: Duration::from_secs(900),
            endpoint: EndpointRecord::loopback(1),
        },
    );
    assert_eq!(
        station.tick(false),
        Some(Exit::Failed(StationError::Unadmitted))
    );
    assert_eq!(*file.held.borrow(), None);
}

/// An endpoint that cannot be published lets the attachment go at once, so the daemon is not left
/// holding a station nobody can reach.
#[test]
fn an_endpoint_that_cannot_be_published_releases_the_attachment() {
    let mut w = world_over(
        Daemon::default(),
        File {
            refuses: true,
            ..File::default()
        },
    );
    assert_eq!(
        w.station.tick(false),
        Some(Exit::Failed(StationError::EndpointUnpublished {
            reason: "no such directory".to_string()
        }))
    );
    assert_eq!(w.daemon.0.borrow().released, 1);
}

/// With nothing using it for the idle bound the station exits, releasing its attachment and
/// taking its endpoint away; any use before then keeps it.
#[test]
fn it_exits_idle_after_the_bound_and_use_keeps_it() {
    let mut w = world();
    w.station.tick(false);
    w.clock.by(899);
    w.busy.0.set(true);
    assert_eq!(w.station.tick(false), None, "used at 899 s");
    w.busy.0.set(false);
    w.clock.by(899);
    assert_eq!(w.station.tick(false), None, "idle 899 s since its last use");
    w.clock.by(1);
    assert_eq!(w.station.tick(false), Some(Exit::Idle));
    assert_eq!(w.daemon.0.borrow().released, 1);
    assert_eq!(*w.file.held.borrow(), None);
}

/// Asked to stop, it releases and retracts; asked before it attached, it never attaches.
#[test]
fn a_stop_releases_what_it_holds_and_attaches_nothing_if_asked_first() {
    let mut w = world();
    w.station.tick(false);
    assert_eq!(w.station.tick(true), Some(Exit::Stopped));
    assert_eq!(w.daemon.0.borrow().released, 1);
    assert_eq!(*w.file.held.borrow(), None);

    let mut early = world();
    assert_eq!(early.station.tick(true), Some(Exit::Stopped));
    assert_eq!(early.daemon.0.borrow().attaches, 0);
}

/// A site's lock in a cell, shared by every station of the site: taken at once or not at all.
#[derive(Clone, Default)]
struct Taken(Rc<Cell<bool>>);

impl SiteLock for Taken {
    fn take(&mut self) -> Result<(), StationError> {
        match self.0.replace(true) {
            true => Err(StationError::SiteHeld),
            false => Ok(()),
        }
    }
}

/// A station of the site whose lock is `lock`, over a daemon and endpoint of its own, in use.
fn holding(
    lock: &Taken,
) -> (
    Station<Taken, Daemon, File, Moved, Busy>,
    Daemon,
    File,
    Moved,
) {
    let (daemon, file, clock) = (Daemon::default(), File::default(), Moved::default());
    let station = Station::new(
        lock.clone(),
        daemon.clone(),
        file.clone(),
        clock.clone(),
        Busy(Rc::new(Cell::new(true))),
        Config {
            idle_after: Duration::from_secs(900),
            endpoint: EndpointRecord::loopback(40123),
        },
    );
    (station, daemon, file, clock)
}

/// A second station is refused while one holds the site's lock: it never attaches and publishes
/// nothing, so the first keeps the site.
#[test]
fn a_second_station_is_refused_while_one_holds_the_site() {
    let lock = Taken::default();
    let (mut first, _, _, _) = holding(&lock);
    assert_eq!(first.tick(false), None);
    let (mut second, daemon, file, _) = holding(&lock);
    assert_eq!(
        second.tick(false),
        Some(Exit::Failed(StationError::SiteHeld))
    );
    assert_eq!(
        daemon.0.borrow().attaches,
        0,
        "it did not even ask the daemon"
    );
    assert_eq!(*file.held.borrow(), None);
    assert!(first.attached(), "the first still holds the site");
}

/// A station that goes on for ages with the daemon silent (there is no renewal to miss) is hung
/// or cut off, not gone: it keeps the station role, so a second station is still refused. Only
/// its death frees the site.
#[test]
fn a_hung_but_alive_station_keeps_the_site() {
    let lock = Taken::default();
    let (mut first, _, _, clock) = holding(&lock);
    assert_eq!(first.tick(false), None);
    for _ in 0..30 {
        clock.by(300);
        assert_eq!(first.tick(false), None, "it goes on, heard or not");
    }
    assert!(first.attached());
    let (mut second, _, _, _) = holding(&lock);
    assert_eq!(
        second.tick(false),
        Some(Exit::Failed(StationError::SiteHeld))
    );
}
