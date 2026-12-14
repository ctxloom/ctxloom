//! The holder records over the kernel's real aggregates (`TestEdge`): a
//! site's record is what its station stream holds, so a station attached,
//! released or never launched is admitted as the stream says.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, Credential, Gate};
use run_launcher::fakes::TestEdge;
use run_ports::{Bearer, HolderId, Token, TokenSource};
use runs_application::{
    ChildEvidence, ChildPlans, Holder, HolderGate, HolderPrincipal, HolderRecords, Issued,
    RunFacts, SiteKind,
};
use station::StationKind;

use super::StoreHolderRecords;
use crate::{LaunchStation, Presented, StationAttach, StationHosts};

const SITE: &str = "host-1";

struct Hosts;

impl StationHosts for Hosts {
    fn start(&self, _: &str, _: &Token) -> Result<u32, String> {
        Ok(1)
    }
}

struct Fixed(u8);

impl TokenSource for Fixed {
    fn mint(&self) -> Token {
        Token::from_bytes([self.0; 32])
    }
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<runs_application::OwnerPlace> {
        None
    }
}

fn site() -> HolderId {
    HolderId::site(SITE)
}

fn world() -> (Arc<TestEdge>, Arc<StoreHolderRecords<TestEdge>>) {
    let edge = Arc::new(TestEdge::new());
    let records = Arc::new(StoreHolderRecords::new(Arc::clone(&edge)));
    (edge, records)
}

/// A station launched with `bootstrap` (minted from byte 1) and attached; its attach key is byte 0xee.
async fn attached(edge: &Arc<TestEdge>) {
    let launcher = LaunchStation::new(Arc::clone(edge), edge.stations(), Arc::new(Fixed(1)), Hosts);
    launcher.launch(SITE).await.unwrap();
    StationAttach::new(Arc::clone(edge), Arc::new(Fixed(0xee)))
        .exchange(Presented {
            site: SITE,
            bootstrap: &Token::from_bytes([1; 32]),
            kind: StationKind::Host,
            parent: "",
        })
        .await
        .unwrap();
}

/// The station's departure recorded, as its clean exit or the daemon's dropped connection does.
async fn released(edge: &Arc<TestEdge>) {
    edge.record(crate::station_attach::fact_book(
        SITE,
        station::ReportRelease {
            site: SITE.to_string(),
        },
        "station:host-1:released:1".to_string(),
    ))
    .await
    .unwrap();
}

fn gate(records: &Arc<StoreHolderRecords<TestEdge>>) -> HolderGate {
    HolderGate::new(
        Arc::clone(records) as Arc<dyn HolderRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed(0xee)),
    )
}

fn presented(token: &Token) -> Credential {
    Credential::bearer(Bearer::compose_for(&site(), token).expose().as_bytes())
}

/// A site no station was launched for has no record, and a run that is not there has none.
#[tokio::test]
async fn an_unknown_site_and_an_unknown_run_have_no_record() {
    let (_, records) = world();
    assert!(records.record(&site()).await.is_none());
    assert!(records
        .record(&HolderId::run("5f0c7a52-1111-5111-8111-000000000001"))
        .await
        .is_none());
}

/// A launched site's record holds its unspent bootstrap and no attach key, at epoch 0: the bootstrap is admitted for the exchange and nothing else.
#[tokio::test]
async fn a_launched_site_holds_only_its_bootstrap() {
    let (edge, records) = world();
    LaunchStation::new(
        Arc::clone(&edge),
        edge.stations(),
        Arc::new(Fixed(1)),
        Hosts,
    )
    .launch(SITE)
    .await
    .unwrap();
    let record = records.record(&site()).await.expect("a record");
    assert_eq!(record.bootstrap, Token::from_bytes([1; 32]).digest());
    assert_eq!(record.attach, None);
    let gate = gate(&records);
    let bootstrap = presented(&Token::from_bytes([1; 32]));
    assert!(gate
        .identify(Arrival::Loopback, Some(&bootstrap))
        .await
        .is_err());
    assert!(gate.bootstrap(&bootstrap).await.is_ok());
}

/// An attached station is admitted by its attach key as the station of the kind the stream holds, and its spent bootstrap admits nothing.
#[tokio::test]
async fn an_attached_station_is_admitted_with_the_streams_kind() {
    let (edge, records) = world();
    attached(&edge).await;
    let record = records.record(&site()).await.expect("a record");
    let HolderPrincipal::Site(principal) = &record.principal else {
        panic!("a site")
    };
    assert_eq!(principal.kind, SiteKind::Host);
    assert_eq!(record.attach, Some(Token::from_bytes([0xee; 32]).digest()));
    let gate = gate(&records);
    let admitted = gate
        .identify(
            Arrival::Loopback,
            Some(&presented(&Token::from_bytes([0xee; 32]))),
        )
        .await
        .expect("admitted");
    let Holder::Site(station) = admitted.identity() else {
        panic!("a station")
    };
    assert_eq!(station.site, SITE);
    let spent = presented(&Token::from_bytes([1; 32]));
    assert!(gate
        .identify(Arrival::Loopback, Some(&spent))
        .await
        .is_err());
    assert!(gate.bootstrap(&spent).await.is_err());
}

/// A site's attach key is issued by the attachment itself (the station exchange), never by the holder gate's exchange: an issue through the records is refused.
#[tokio::test]
async fn a_site_key_is_not_issued_through_the_records() {
    let (edge, records) = world();
    attached(&edge).await;
    assert_eq!(
        records
            .issue(&site(), Token::from_bytes([9; 32]).digest())
            .await,
        Issued::Already
    );
}

/// A released attachment fences its station: the key it held admits nothing and the station admitted before is no longer valid, and the bootstrap it spent does not come back.
#[tokio::test]
async fn a_released_station_is_fenced_and_its_spent_bootstrap_stays_spent() {
    let (edge, records) = world();
    attached(&edge).await;
    let gate = gate(&records);
    let key = presented(&Token::from_bytes([0xee; 32]));
    let admitted = gate
        .identify(Arrival::Loopback, Some(&key))
        .await
        .expect("admitted");
    released(&edge).await;
    let record = records.record(&site()).await.expect("a record");
    assert_eq!(record.attach, None, "the release revoked the key");
    assert!(gate.identify(Arrival::Loopback, Some(&key)).await.is_err());
    assert!(!gate.still_valid(admitted.identity()).await);
    assert!(
        gate.bootstrap(&presented(&Token::from_bytes([1; 32])))
            .await
            .is_err(),
        "a spent bootstrap is not unspent by a release"
    );
}

/// An edge that notes where each read of a station stream began.
struct Counting {
    inner: Arc<TestEdge>,
    from: std::sync::Mutex<Vec<u64>>,
}

impl run_ports::Edge for Counting {
    fn serve(
        &self,
        book: angzarr_embedded::v1::CommandBook,
        arrival: run_ports::Arrival,
    ) -> impl std::future::Future<Output = Result<angzarr_embedded::Answered, run_ports::Unserved>> + Send
    {
        self.inner.serve(book, arrival)
    }

    fn handle(
        &self,
        book: angzarr_embedded::v1::CommandBook,
    ) -> impl std::future::Future<
        Output = Result<
            angzarr_embedded::Answered,
            angzarr_embedded::Failure<angzarr_embedded::Rejected>,
        >,
    > + Send {
        self.inner.handle(book)
    }

    fn record(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
    ) -> impl std::future::Future<
        Output = Result<
            angzarr_embedded::Answered,
            angzarr_embedded::Failure<angzarr_embedded::Rejected>,
        >,
    > + Send {
        self.inner.record(book)
    }

    fn events(
        &self,
        cover: &angzarr_embedded::v1::Cover,
        from: u64,
    ) -> impl std::future::Future<
        Output = Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError>,
    > + Send {
        if cover.aggregate == station::STATION_DOMAIN {
            self.from.lock().unwrap().push(from);
        }
        self.inner.events(cover, from)
    }

    fn head(
        &self,
        cover: &angzarr_embedded::v1::Cover,
    ) -> impl std::future::Future<Output = Result<u64, angzarr_embedded::StoreError>> + Send {
        self.inner.head(cover)
    }
}

use run_ports::Edge as _;

/// A site's record is folded once and kept current: the next read asks the store only for what the stream gained since, and still sees it.
#[tokio::test]
async fn a_second_read_of_a_site_reads_only_what_the_stream_gained() {
    let (edge, _) = world();
    attached(&edge).await;
    let counting = Arc::new(Counting {
        inner: Arc::clone(&edge),
        from: Default::default(),
    });
    let records = StoreHolderRecords::new(Arc::clone(&counting));
    let first = records.record(&site()).await.expect("a record");
    assert!(first.attach.is_some());
    released(&edge).await;
    let second = records.record(&site()).await.expect("a record");
    assert_eq!(second.attach, None, "the release is seen");
    let reads = counting.from.lock().unwrap().clone();
    assert_eq!(reads[0], 0, "the first read is the whole stream");
    assert!(
        reads[1] > 0,
        "the second read starts after what was folded: {reads:?}"
    );
}

/// No run is fronted by a station until a run records its site: the store's record of a run names none, so a station cannot act for it, and the day a run records one must change this on purpose.
#[tokio::test]
async fn a_run_in_the_store_is_fronted_by_no_station() {
    use run_launcher::fakes::{enqueued, HARP, SESSION};
    use run_ports::Edge as _;
    let (edge, records) = world();
    enqueued(&edge, SESSION, HARP).await;
    let root = runs::run_root(SESSION, 1);
    edge.record(runs_application::credential_book(
        &root,
        runs::CredentialKind::Bootstrap,
        Token::from_bytes([7; 32]).digest().as_bytes(),
    ))
    .await
    .unwrap();
    let run = uuid::Uuid::from_slice(&root.value).unwrap().to_string();
    let held = records
        .record(&HolderId::run(&run))
        .await
        .expect("a run's record");
    let HolderPrincipal::Run(principal) = held.principal else {
        panic!("a run")
    };
    assert_eq!(principal.fronted_by, None);
    assert!(principal.live);
}

/// An edge that answers a station stream as one the store recreated: its head has fallen behind what was folded, and its pages begin again.
struct Recreated {
    inner: Arc<TestEdge>,
    from: std::sync::Mutex<Vec<u64>>,
}

impl run_ports::Edge for Recreated {
    fn serve(
        &self,
        book: angzarr_embedded::v1::CommandBook,
        arrival: run_ports::Arrival,
    ) -> impl std::future::Future<Output = Result<angzarr_embedded::Answered, run_ports::Unserved>> + Send
    {
        self.inner.serve(book, arrival)
    }

    fn handle(
        &self,
        book: angzarr_embedded::v1::CommandBook,
    ) -> impl std::future::Future<
        Output = Result<
            angzarr_embedded::Answered,
            angzarr_embedded::Failure<angzarr_embedded::Rejected>,
        >,
    > + Send {
        self.inner.handle(book)
    }

    fn record(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
    ) -> impl std::future::Future<
        Output = Result<
            angzarr_embedded::Answered,
            angzarr_embedded::Failure<angzarr_embedded::Rejected>,
        >,
    > + Send {
        self.inner.record(book)
    }

    fn events(
        &self,
        cover: &angzarr_embedded::v1::Cover,
        from: u64,
    ) -> impl std::future::Future<
        Output = Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError>,
    > + Send {
        if cover.aggregate == station::STATION_DOMAIN {
            self.from.lock().unwrap().push(from);
        }
        self.inner.events(cover, from)
    }

    fn head(
        &self,
        cover: &angzarr_embedded::v1::Cover,
    ) -> impl std::future::Future<Output = Result<u64, angzarr_embedded::StoreError>> + Send {
        // A purged and recreated stream has fewer events than were folded.
        let _ = cover;
        async { Ok(1) }
    }
}

/// A station stream the store purged and recreated is folded again from its first page: the cache that held the old one does not hide the new, whose head is behind what it had folded.
#[tokio::test]
async fn a_recreated_station_stream_is_folded_again_from_its_start() {
    let (edge, _) = world();
    attached(&edge).await;
    let recreated = Arc::new(Recreated {
        inner: Arc::clone(&edge),
        from: Default::default(),
    });
    let records = StoreHolderRecords::new(Arc::clone(&recreated));
    records.record(&site()).await.expect("a record");
    let folded_to = recreated.from.lock().unwrap().len();
    assert_eq!(folded_to, 1);
    records.record(&site()).await.expect("a record");
    let reads = recreated.from.lock().unwrap().clone();
    assert_eq!(
        reads.last(),
        Some(&0),
        "its head fell behind what was folded, so it is read from its start: {reads:?}"
    );
}
