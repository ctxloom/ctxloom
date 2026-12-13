//! A station's attachment from the daemon's side, over the kernel's real
//! aggregates (`TestEdge`): the exchange of its bootstrap, and the effect that
//! records one and starts its process.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::{Failure, KernelError, Payload as _, StoreError};
use run_launcher::fakes::TestEdge;
use run_ports::{Edge as _, Token, TokenSource};
use station::{StationKind, StationRejection};

use super::{AttachError, LaunchStation, Launched, Presented, StationAttach, StationHosts};
use crate::{Liveness, Monotonic};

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

/// A clock a test moves.
#[derive(Clone, Default)]
struct Moved(Arc<Mutex<Duration>>);

impl Monotonic for Moved {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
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
    liveness: Arc<Liveness>,
    spawns: Spawns,
}

fn world() -> World {
    let clock = Moved::default();
    World {
        edge: Arc::new(TestEdge::new()),
        liveness: Arc::new(Liveness::new(Arc::new(clock))),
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

    /// The attach side, its attach keys minted from `offset` on so they differ from bootstraps.
    fn attach(&self, started: Option<angzarr_embedded::Timestamp>) -> StationAttach<TestEdge> {
        struct Keys;
        impl TokenSource for Keys {
            fn mint(&self) -> Token {
                Token::from_bytes([0xee; 32])
            }
        }
        StationAttach::new(
            Arc::clone(&self.edge),
            self.edge.stations(),
            Arc::clone(&self.liveness),
            Arc::new(Keys),
            started,
        )
    }
}

fn presented(bootstrap: &Token) -> Presented<'_> {
    Presented {
        site: SITE,
        bootstrap,
        ttl_seconds: 30,
        kind: StationKind::Host,
        parent: "",
        take_over: false,
        request: "",
    }
}

/// A site with no attachment is launched: a bootstrap is recorded for epoch 1 and a process is
/// started with the token whose digest it is.
#[tokio::test]
async fn a_launch_records_a_bootstrap_and_starts_the_process_with_its_token() {
    let w = world();
    assert_eq!(
        w.launcher().launch(SITE).await,
        Ok(Launched::Started {
            epoch: 1,
            pid: 4242
        })
    );
    let started = w.spawns.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    let attached = w
        .attach(None)
        .exchange(presented(&started[0]))
        .await
        .unwrap();
    assert_eq!(attached.epoch, 1, "the token started is the one recorded");
}

/// An attach spends the bootstrap and records the attach key's digest: the epoch and the key come
/// back, the stream holds the key's digest, and a second exchange with the spent bootstrap is
/// refused.
#[tokio::test]
async fn an_exchange_attaches_records_the_attach_key_and_spends_the_bootstrap() {
    let w = world();
    w.launcher().launch(SITE).await.unwrap();
    let bootstrap = w.spawns.started.lock().unwrap()[0].clone();
    let attached = w
        .attach(None)
        .exchange(presented(&bootstrap))
        .await
        .unwrap();
    assert_eq!(
        (attached.epoch, attached.attach_key.as_bytes()[0]),
        (1, 0xee)
    );
    let row = w.edge.stations().index().site(SITE).unwrap();
    assert!(row.live);
    let again = w.attach(None).exchange(presented(&bootstrap)).await;
    assert_eq!(
        again.unwrap_err(),
        AttachError::Refused(StationRejection::StationHeld { epoch: 1 })
    );
}

/// A launch for a site a station holds starts nothing, and says which epoch holds it.
#[tokio::test]
async fn a_launch_for_a_held_site_starts_nothing() {
    let w = world();
    w.launcher().launch(SITE).await.unwrap();
    let bootstrap = w.spawns.started.lock().unwrap()[0].clone();
    w.attach(None)
        .exchange(presented(&bootstrap))
        .await
        .unwrap();
    assert_eq!(
        w.launcher().launch(SITE).await,
        Ok(Launched::Held { epoch: 1 })
    );
    assert_eq!(w.spawns.started.lock().unwrap().len(), 1);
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
        w.attach(None)
            .exchange(presented(&started[0]))
            .await
            .unwrap_err(),
        AttachError::Refused(StationRejection::BootstrapInvalid),
        "the lost bootstrap buys nothing"
    );
    assert_eq!(
        w.attach(None)
            .exchange(presented(&started[1]))
            .await
            .unwrap()
            .epoch,
        1
    );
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

/// A station that stopped renewing is replaced by an attach with a bootstrap of its own only once
/// the daemon's start plus its time has passed; before that the holder, which a restarted
/// daemon has not heard from, is left alone.
#[tokio::test]
async fn a_silent_holder_is_replaced_only_past_the_daemons_start_plus_its_time() {
    let w = world();
    w.launcher().launch(SITE).await.unwrap();
    let first = w.spawns.started.lock().unwrap()[0].clone();
    w.attach(None).exchange(presented(&first)).await.unwrap();
    // The daemon restarts: it has heard no one, so the holder is silent to it.
    let started = Some(w.edge.now());
    let second = Token::from_bytes([0x55; 32]);
    w.edge
        .handle(super::fact_book(
            SITE,
            station::RecordStationCredential {
                site: SITE.to_string(),
                kind: station::StationCredentialKind::Bootstrap,
                digest: second.digest().as_bytes().to_vec(),
            },
            station::bootstrap_key(SITE, 2, second.digest().as_bytes()),
        ))
        .await
        .unwrap();
    w.edge.advance(5);
    assert_eq!(
        w.attach(started)
            .exchange(presented(&second))
            .await
            .unwrap_err(),
        AttachError::Refused(StationRejection::StationHeld { epoch: 1 }),
        "within the daemon's start plus its time"
    );
    w.edge.advance(30);
    let attached = w
        .attach(started)
        .exchange(presented(&second))
        .await
        .unwrap();
    assert_eq!(attached.epoch, 2, "past it, the silent holder is replaced");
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

/// The attach key's epoch is the one the aggregate gave the attach (the epoch the daemon's view
/// saw, plus one), not one read back from the index: an index that lags the kernel's fold would
/// give the OLD epoch, whose key is the previous attachment's, and the new key's digest would be
/// dropped as a DUPLICATE.
#[tokio::test]
async fn the_attach_keys_epoch_is_the_one_the_attach_took_even_when_the_index_lags() {
    use angzarr_embedded::angzarr_router::hpb::ProjectRequest;
    use angzarr_embedded::ProjectorHandler as _;
    let w = world();
    w.launcher().launch(SITE).await.unwrap();
    let first = w.spawns.started.lock().unwrap()[0].clone();
    w.attach(None).exchange(presented(&first)).await.unwrap();
    // An index that folded the first attachment and nothing since.
    let lagging = station_index::StationIndexes::default();
    let cover = super::cover_of(SITE);
    let pages = w.edge.events(&cover, 0).await.unwrap();
    lagging
        .dispatch(&ProjectRequest {
            events: Some(angzarr_embedded::v1::EventBook {
                next_sequence: pages.last().map_or(0, |page| page.sequence + 1),
                cover: Some(cover),
                pages,
                snapshot: None,
                ..Default::default()
            }),
        })
        .await
        .unwrap();
    let second = Token::from_bytes([0x66; 32]);
    w.edge
        .handle(super::fact_book(
            SITE,
            station::RecordStationCredential {
                site: SITE.to_string(),
                kind: station::StationCredentialKind::Bootstrap,
                digest: second.digest().as_bytes().to_vec(),
            },
            station::bootstrap_key(SITE, 2, second.digest().as_bytes()),
        ))
        .await
        .unwrap();
    w.edge.advance(60);
    struct Keys;
    impl TokenSource for Keys {
        fn mint(&self) -> Token {
            Token::from_bytes([0x77; 32])
        }
    }
    let started = Some(angzarr_embedded::Timestamp {
        seconds: 0,
        nanos: 0,
    });
    let attach = StationAttach::new(
        Arc::clone(&w.edge),
        lagging,
        Arc::clone(&w.liveness),
        Arc::new(Keys),
        started,
    );
    let attached = attach.exchange(presented(&second)).await.unwrap();
    assert_eq!(attached.epoch, 2, "the second attachment's epoch");
    let held = w.edge.stations().index().site(SITE).unwrap();
    assert_eq!(held.epoch, 2);
    // The key's digest is on the stream: its fact was not a DUPLICATE of epoch 1's.
    let events = w.edge.events(&super::cover_of(SITE), 0).await.unwrap();
    let issued = events
        .iter()
        .filter_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                station::StationEvent::from_any(any).ok()
            }
            _ => None,
        })
        .filter(|event| {
            matches!(event, station::StationEvent::StationCredentialIssued(issued)
                if issued.kind == station::StationCredentialKind::Attach && issued.epoch == 2)
        })
        .count();
    assert_eq!(issued, 1, "the epoch-2 attach key was recorded");
}
