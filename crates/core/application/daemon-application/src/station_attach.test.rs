//! A station's attachment from the daemon's side, over the kernel's real
//! aggregates (`TestEdge`): the exchange of its bootstrap, and the effect that
//! records one and starts its process. Which process is the site's one station is the site's lock,
//! not the record, so an attachment still recorded is replaced by the next attach.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::{Failure, KernelError, Payload as _, StoreError};
use run_launcher::fakes::TestEdge;
use run_ports::{Edge as _, Token, TokenSource};
use station::{StationKind, StationRejection};

use super::{AttachError, LaunchStation, Launched, Presented, StationAttach, StationHosts};

const SITE: &str = "host-1";

/// Tokens that differ by a counter, as a test's source: each mint is the next.
#[derive(Default)]
struct Counting(AtomicU8);

impl TokenSource for Counting {
    fn mint(&self) -> Token {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Token::from_bytes([n; 32])
    }
}

/// Hosts that record each start and answer a pid, or refuse.
#[derive(Clone, Default)]
struct Spawns {
    started: Arc<Mutex<Vec<Token>>>,
    refuse: bool,
}

impl StationHosts for Spawns {
    fn start(&self, site: &str, bootstrap: &Token) -> Result<u32, String> {
        assert_eq!(site, SITE);
        if self.refuse {
            return Err("no process".to_string());
        }
        self.started.lock().unwrap().push(bootstrap.clone());
        Ok(4242)
    }
}

struct World {
    edge: Arc<TestEdge>,
    spawns: Spawns,
}

fn world() -> World {
    World {
        edge: Arc::new(TestEdge::new()),
        spawns: Spawns::default(),
    }
}

impl World {
    fn launcher(&self) -> LaunchStation<TestEdge, Spawns> {
        LaunchStation::new(
            Arc::clone(&self.edge),
            self.edge.stations(),
            Arc::new(Counting::default()),
            self.spawns.clone(),
        )
    }

    /// The attach side, its attach keys minted from `byte` on.
    fn attach(&self, byte: u8) -> StationAttach<TestEdge> {
        StationAttach::new(
            Arc::clone(&self.edge),
            Arc::new(Counting(AtomicU8::new(byte))),
        )
    }
}

fn presented(bootstrap: &Token) -> Presented<'_> {
    Presented {
        site: SITE,
        bootstrap,
        kind: StationKind::Host,
        parent: "",
    }
}

/// A site with no attachment is launched: a bootstrap is recorded and a process is started with
/// the token whose digest it is.
#[tokio::test]
async fn a_launch_records_a_bootstrap_and_starts_the_process_with_its_token() {
    let w = world();
    assert_eq!(
        w.launcher().launch(SITE).await,
        Ok(Launched::Started { pid: 4242 })
    );
    let started = w.spawns.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    w.attach(0xe0)
        .exchange(presented(&started[0]))
        .await
        .expect("the token started is the one recorded");
}

/// An attach spends the bootstrap and records the attach key's digest: the key comes back, the
/// stream holds its digest, and a second exchange with the spent bootstrap is refused.
#[tokio::test]
async fn an_exchange_attaches_records_the_attach_key_and_spends_the_bootstrap() {
    let w = world();
    w.launcher().launch(SITE).await.unwrap();
    let bootstrap = w.spawns.started.lock().unwrap()[0].clone();
    let attached = w
        .attach(0xe0)
        .exchange(presented(&bootstrap))
        .await
        .unwrap();
    assert_eq!(attached.attach_key.as_bytes()[0], 0xe1);
    let row = w.edge.stations().index().site(SITE).unwrap();
    assert!(row.live);
    let again = w.attach(0xe0).exchange(presented(&bootstrap)).await;
    assert_eq!(
        again.unwrap_err(),
        AttachError::Refused(StationRejection::BootstrapInvalid)
    );
}

/// A launch for a site the record shows attached still starts a process: the record may be a dead
/// station's (the kernel freed its lock when it died), and the process finds the lock held, and
/// exits, if a station does hold it.
#[tokio::test]
async fn a_launch_for_a_site_recorded_attached_still_starts_a_process() {
    let w = world();
    w.launcher().launch(SITE).await.unwrap();
    let bootstrap = w.spawns.started.lock().unwrap()[0].clone();
    w.attach(0xe0)
        .exchange(presented(&bootstrap))
        .await
        .unwrap();
    assert_eq!(
        w.launcher().launch(SITE).await,
        Ok(Launched::Started { pid: 4242 })
    );
    assert_eq!(w.spawns.started.lock().unwrap().len(), 2);
}

/// The next station's attach over a record its dead predecessor left replaces it and its attach
/// key: the new key is the one the stream holds.
#[tokio::test]
async fn an_attach_over_a_dead_stations_record_replaces_its_attach_key() {
    let w = world();
    let launcher = w.launcher();
    launcher.launch(SITE).await.unwrap();
    let first = w.spawns.started.lock().unwrap()[0].clone();
    let old = w.attach(0xe0).exchange(presented(&first)).await.unwrap();
    launcher.launch(SITE).await.unwrap();
    let second = w.spawns.started.lock().unwrap()[1].clone();
    let new = w.attach(0xf0).exchange(presented(&second)).await.unwrap();
    assert_ne!(old.attach_key.as_bytes(), new.attach_key.as_bytes());
    let events = w.edge.events(&super::cover_of(SITE), 0).await.unwrap();
    let attaches = events
        .iter()
        .filter_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                station::StationEvent::from_any(any).ok()
            }
            _ => None,
        })
        .filter(|event| matches!(event, station::StationEvent::StationAttached(_)))
        .count();
    assert_eq!(attaches, 2, "the second attach was recorded over the first");
}

/// A launch that died before its station attached leaves an unspent bootstrap: the relaunch's own
/// replaces it, the lost one buys nothing, and the relaunch attaches.
#[tokio::test]
async fn a_relaunch_after_a_dead_launch_replaces_the_bootstrap_and_attaches() {
    let w = world();
    let launcher = w.launcher();
    launcher.launch(SITE).await.unwrap();
    launcher.launch(SITE).await.unwrap();
    let started = w.spawns.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2);
    assert_eq!(
        w.attach(0xe0)
            .exchange(presented(&started[0]))
            .await
            .unwrap_err(),
        AttachError::Refused(StationRejection::BootstrapInvalid),
        "the lost bootstrap buys nothing"
    );
    w.attach(0xe0)
        .exchange(presented(&started[1]))
        .await
        .unwrap();
}

/// A process the host could not start is no launch: the error is the host's.
#[tokio::test]
async fn a_launch_whose_process_did_not_start_says_why() {
    let w = World {
        spawns: Spawns {
            refuse: true,
            ..Spawns::default()
        },
        ..world()
    };
    assert_eq!(
        w.launcher().launch(SITE).await,
        Err("no process".to_string())
    );
}

/// An edge that refuses every command of the core's own, as a kernel that failed would.
struct Refusing(Arc<TestEdge>);

impl run_ports::Edge for Refusing {
    async fn serve(
        &self,
        book: angzarr_embedded::v1::CommandBook,
        arrival: run_ports::Arrival,
    ) -> Result<angzarr_embedded::Answered, run_ports::Unserved> {
        self.0.serve(book, arrival).await
    }

    async fn handle(
        &self,
        _: angzarr_embedded::v1::CommandBook,
    ) -> Result<angzarr_embedded::Answered, Failure<angzarr_embedded::Rejected>> {
        Err(Failure::Kernel(KernelError::Store(StoreError::Conflict {
            stream: Box::default(),
            expected: 0,
            actual: 1,
        })))
    }

    async fn record(
        &self,
        _: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<angzarr_embedded::Answered, Failure<angzarr_embedded::Rejected>> {
        Err(Failure::Kernel(KernelError::Store(StoreError::Conflict {
            stream: Box::default(),
            expected: 0,
            actual: 1,
        })))
    }

    async fn events(
        &self,
        cover: &angzarr_embedded::v1::Cover,
        from: u64,
    ) -> Result<Vec<angzarr_embedded::v1::EventPage>, StoreError> {
        self.0.events(cover, from).await
    }

    async fn head(&self, cover: &angzarr_embedded::v1::Cover) -> Result<u64, StoreError> {
        self.0.head(cover).await
    }
}

/// Rule 3: the bootstrap's fact is recorded BEFORE the process starts, so a record the kernel
/// refused starts nothing: the launch is an error and the host was never asked.
#[tokio::test]
async fn a_launch_whose_bootstrap_was_not_recorded_starts_no_process() {
    let w = world();
    let launcher = LaunchStation::new(
        Arc::new(Refusing(Arc::clone(&w.edge))),
        w.edge.stations(),
        Arc::new(Counting::default()),
        w.spawns.clone(),
    );
    let launched = launcher.launch(SITE).await;
    assert!(
        launched
            .as_ref()
            .is_err_and(|why| why.contains("not recorded")),
        "{launched:?}"
    );
    assert!(
        w.spawns.started.lock().unwrap().is_empty(),
        "no process was started"
    );
}
