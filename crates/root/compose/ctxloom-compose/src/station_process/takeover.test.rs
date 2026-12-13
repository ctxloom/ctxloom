//! A station taken over stops itself: the old holder's next renewal carries
//! its epoch, which the site no longer holds, and the station's own state
//! machine ends on the stale epoch. The daemon side is the real takeover over
//! the kernel's aggregates; the station side is `site-station`'s machine with
//! a link that judges a renewal as the holder gate does (design 7.2: every
//! site call is checked against the current epoch).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_application::{Liveness, Monotonic, StationHosts, TakeOver, TakenOver};
use run_launcher::fakes::TestEdge;
use run_ports::{Token, TokenSource};
use site_station::{
    Attachment, Clock, Config, EndpointFile, EndpointRecord, Exit, Link, Station, StationError,
    Usage,
};

const SITE: &str = "host-1";

struct Fresh;

impl TokenSource for Fresh {
    fn mint(&self) -> Token {
        use std::sync::atomic::{AtomicU8, Ordering};
        static NEXT: AtomicU8 = AtomicU8::new(1);
        Token::from_bytes([NEXT.fetch_add(1, Ordering::SeqCst); 32])
    }
}

struct Still;

impl Monotonic for Still {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

#[derive(Clone, Default)]
struct Spawns(Arc<Mutex<u32>>);

impl StationHosts for Spawns {
    fn start(&self, _: &str, _: &Token) -> Result<u32, String> {
        *self.0.lock().unwrap() += 1;
        Ok(1)
    }
}

/// The link of the station that holds the site at `attachment`: a renewal is
/// admitted while the site's record still holds that epoch, and is refused as
/// superseded once another epoch does.
struct Gated {
    edge: Arc<TestEdge>,
    attachment: Attachment,
}

impl Link for Gated {
    fn attach(&mut self) -> Result<Attachment, StationError> {
        Ok(self.attachment.clone())
    }

    fn renew(&mut self, held: &Attachment) -> Result<(), StationError> {
        match self.edge.stations().index().site(SITE) {
            Some(row) if row.live && row.epoch == held.epoch => Ok(()),
            _ => Err(StationError::Superseded { epoch: held.epoch }),
        }
    }

    fn release(&mut self, _: &Attachment) {}
}

struct Moved(Rc<Cell<Duration>>);

impl Clock for Moved {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

struct NoFile;

impl EndpointFile for NoFile {
    fn publish(&mut self, _: &EndpointRecord) -> Result<(), String> {
        Ok(())
    }

    fn retract(&mut self) {}
}

struct Busy;

impl Usage for Busy {
    fn in_use(&self) -> bool {
        true
    }
}

/// The station that holds the site at epoch 1 renews while it holds it, and the takeover that
/// attaches epoch 2 makes its next renewal stale: the station ends `Superseded` on epoch 1, with
/// no one telling it.
#[tokio::test]
async fn test_a_station_taken_over_stops_itself_at_its_next_renewal() {
    let edge = Arc::new(TestEdge::new());
    let takeover = TakeOver::new(
        Arc::clone(&edge),
        edge.stations(),
        Arc::new(Liveness::new(Arc::new(Still))),
        Arc::new(Fresh),
        Spawns::default(),
        None,
    );
    let first = takeover.take_over(SITE, false, "req-1").await;
    assert!(matches!(first, Ok(TakenOver::Started { epoch: 1, .. })));
    let now = Rc::new(Cell::new(Duration::ZERO));
    let mut old = Station::new(
        Gated {
            edge: Arc::clone(&edge),
            attachment: Attachment {
                epoch: 1,
                ttl_seconds: 30,
            },
        },
        NoFile,
        Moved(Rc::clone(&now)),
        Busy,
        Config {
            idle_after: Duration::from_secs(900),
            endpoint: EndpointRecord::loopback(1),
        },
    );
    assert_eq!(old.tick(false), None, "attached");
    now.set(Duration::from_secs(11));
    assert_eq!(old.tick(false), None, "renewed while it holds the site");

    let second = takeover.take_over(SITE, true, "req-2").await;
    assert!(matches!(
        second,
        Ok(TakenOver::Started {
            epoch: 2,
            ended: Some(1),
            ..
        })
    ));
    now.set(Duration::from_secs(22));
    assert_eq!(
        old.tick(false),
        Some(Exit::Failed(StationError::Superseded { epoch: 1 })),
        "its renewal at epoch 1 is stale: the station stops itself"
    );
}
