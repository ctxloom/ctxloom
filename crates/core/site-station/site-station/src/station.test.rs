//! The station's every exit, forced by moving a fake clock between ticks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::{Attachment, Clock, Config, EndpointFile, EndpointRecord, Exit, Link, Station, Usage};
use crate::error::StationError;
use crate::UnadmittedLink;

const TTL: u32 = 30;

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

/// What the link was asked, and how it answers renewals.
#[derive(Default)]
struct Calls {
    attaches: u32,
    renewals: u32,
    released: Vec<u32>,
    /// What each renewal answers, the last repeated.
    renewal_answers: Vec<Result<(), StationError>>,
}

#[derive(Clone, Default)]
struct Daemon(Rc<RefCell<Calls>>);

impl Link for Daemon {
    fn attach(&mut self) -> Result<Attachment, StationError> {
        self.0.borrow_mut().attaches += 1;
        Ok(Attachment {
            epoch: 3,
            ttl_seconds: TTL,
        })
    }

    fn renew(&mut self, _: &Attachment) -> Result<(), StationError> {
        let mut calls = self.0.borrow_mut();
        calls.renewals += 1;
        let at = (calls.renewals as usize - 1).min(calls.renewal_answers.len().saturating_sub(1));
        calls.renewal_answers.get(at).cloned().unwrap_or(Ok(()))
    }

    fn release(&mut self, attachment: &Attachment) {
        self.0.borrow_mut().released.push(attachment.epoch);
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
    station: Station<Daemon, File, Moved, Busy>,
    clock: Moved,
    daemon: Daemon,
    file: File,
    busy: Busy,
}

fn world_over(daemon: Daemon, file: File) -> World {
    let (clock, busy) = (Moved::default(), Busy::default());
    World {
        station: Station::new(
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
    assert_eq!(w.station.attachment().map(|a| a.epoch), Some(3));
}

/// A refused attach ends the station before it publishes anything, and releases nothing.
#[test]
fn a_refused_attach_exits_with_its_reason_and_publishes_nothing() {
    let file = File::default();
    let (clock, busy) = (Moved::default(), Busy::default());
    let mut station = Station::new(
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
    assert_eq!(w.daemon.0.borrow().released, [3]);
}

/// A renewal goes out each third of the attachment's time and no oftener.
#[test]
fn it_renews_each_third_of_its_time_and_no_oftener() {
    let mut w = world();
    w.station.tick(false);
    for _ in 0..9 {
        w.busy.0.set(true);
        w.clock.by(1);
        w.station.tick(false);
    }
    assert_eq!(w.daemon.0.borrow().renewals, 0, "9 s of a 10 s cadence");
    w.clock.by(1);
    w.station.tick(false);
    assert_eq!(w.daemon.0.borrow().renewals, 1);
    for _ in 0..9 {
        w.clock.by(1);
        w.station.tick(false);
    }
    assert_eq!(w.daemon.0.borrow().renewals, 1);
    w.clock.by(1);
    w.station.tick(false);
    assert_eq!(w.daemon.0.borrow().renewals, 2);
}

/// A renewal refused for a stale epoch stops the station: its endpoint is taken away and it
/// releases nothing, for a later attachment holds the site.
#[test]
fn a_stale_epoch_stops_the_station_and_releases_nothing() {
    let mut w = world();
    w.daemon.0.borrow_mut().renewal_answers = vec![Err(StationError::Superseded { epoch: 3 })];
    w.station.tick(false);
    w.busy.0.set(true);
    w.clock.by(10);
    assert_eq!(
        w.station.tick(false),
        Some(Exit::Failed(StationError::Superseded { epoch: 3 }))
    );
    assert_eq!(*w.file.held.borrow(), None);
    assert!(w.daemon.0.borrow().released.is_empty());
}

/// A failed call is tried again at the next renewal, and the station goes on while the attachment
/// has not run out.
#[test]
fn a_failed_renewal_is_tried_again_and_the_station_goes_on() {
    let mut w = world();
    w.daemon.0.borrow_mut().renewal_answers = vec![
        Err(StationError::AttachRefused {
            reason: "down".to_string(),
        }),
        Ok(()),
    ];
    w.station.tick(false);
    w.busy.0.set(true);
    w.clock.by(10);
    assert_eq!(w.station.tick(false), None, "the first renewal failed");
    w.clock.by(10);
    assert_eq!(w.station.tick(false), None, "the second got through");
    assert_eq!(w.daemon.0.borrow().renewals, 2);
}

/// No renewal got through for two thirds of the attachment's time: the station stops itself
/// there, before the daemon (which counts from when it received the last renewal, earlier than
/// when the station heard the answer) can lapse it, so no two stations hold the endpoint.
#[test]
fn a_station_unheard_for_two_thirds_of_its_time_stops_itself_before_the_daemon_can_lapse_it() {
    let mut w = world();
    w.daemon.0.borrow_mut().renewal_answers = vec![Err(StationError::AttachRefused {
        reason: "down".to_string(),
    })];
    w.station.tick(false);
    w.busy.0.set(true);
    w.clock.by(19);
    assert_eq!(
        w.station.tick(false),
        None,
        "19 s of a 30 s attachment: not yet"
    );
    w.clock.by(1);
    assert_eq!(
        w.station.tick(false),
        Some(Exit::Failed(StationError::Lost { seconds: 20 })),
        "at 20 s, two thirds"
    );
    assert_eq!(*w.file.held.borrow(), None);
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
    assert_eq!(w.daemon.0.borrow().released, [3]);
    assert_eq!(*w.file.held.borrow(), None);
}

/// Asked to stop, it releases and retracts; asked before it attached, it never attaches.
#[test]
fn a_stop_releases_what_it_holds_and_attaches_nothing_if_asked_first() {
    let mut w = world();
    w.station.tick(false);
    assert_eq!(w.station.tick(true), Some(Exit::Stopped));
    assert_eq!(w.daemon.0.borrow().released, [3]);
    assert_eq!(*w.file.held.borrow(), None);

    let mut early = world();
    assert_eq!(early.station.tick(true), Some(Exit::Stopped));
    assert_eq!(early.daemon.0.borrow().attaches, 0);
}

/// A stop raised after the station has attached and renewed a while releases the attachment once,
/// at its epoch, and takes the endpoint away: the signal's whole path through the machine.
#[test]
fn a_stop_raised_after_renewals_releases_once_at_its_epoch() {
    let mut w = world();
    w.station.tick(false);
    w.busy.0.set(true);
    for _ in 0..3 {
        w.clock.by(10);
        assert_eq!(w.station.tick(false), None);
    }
    assert_eq!(w.daemon.0.borrow().renewals, 3);
    assert_eq!(w.station.tick(true), Some(Exit::Stopped));
    assert_eq!(w.daemon.0.borrow().released, [3], "once, at epoch 3");
    assert_eq!(*w.file.held.borrow(), None);
}
