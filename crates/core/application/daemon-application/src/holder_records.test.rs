//! The holder records over the kernel's real aggregates (`TestEdge`): a
//! site's record is what its station stream holds, so a station attached,
//! lapsed or never launched is admitted as the stream says.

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
use crate::{LaunchStation, Liveness, Monotonic, Presented, StationAttach, StationHosts};

const SITE: &str = "host-1";

struct Clock;

impl Monotonic for Clock {
    fn now(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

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
    StationAttach::new(
        Arc::clone(edge),
        edge.stations(),
        Arc::new(Liveness::new(Arc::new(Clock))),
        Arc::new(Fixed(0xee)),
        None,
    )
    .exchange(Presented {
        site: SITE,
        bootstrap: &Token::from_bytes([1; 32]),
        ttl_seconds: 30,
        kind: StationKind::Host,
        parent: "",
        take_over: false,
        request: "",
    })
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
    assert_eq!(record.epoch, 0);
    let gate = gate(&records);
    let bootstrap = presented(&Token::from_bytes([1; 32]));
    assert!(gate
        .identify(Arrival::Loopback, Some(&bootstrap))
        .await
        .is_err());
    assert!(gate.bootstrap(&bootstrap).await.is_ok());
}

/// An attached station is admitted by its attach key as the station of the epoch and kind the stream holds, and its spent bootstrap admits nothing.
#[tokio::test]
async fn an_attached_station_is_admitted_at_the_streams_epoch_and_kind() {
    let (edge, records) = world();
    attached(&edge).await;
    let record = records.record(&site()).await.expect("a record");
    let HolderPrincipal::Site(principal) = &record.principal else {
        panic!("a site")
    };
    assert_eq!((principal.epoch, principal.kind), (1, SiteKind::Host));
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
    assert_eq!((station.site.as_str(), station.epoch), (SITE, 1));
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

/// A lapsed attachment fences its station: the key it held admits nothing and the station admitted before is no longer valid, and the bootstrap it spent does not come back.
#[tokio::test]
async fn a_lapsed_station_is_fenced_and_its_spent_bootstrap_stays_spent() {
    use run_ports::Edge as _;
    let (edge, records) = world();
    attached(&edge).await;
    let gate = gate(&records);
    let key = presented(&Token::from_bytes([0xee; 32]));
    let admitted = gate
        .identify(Arrival::Loopback, Some(&key))
        .await
        .expect("admitted");
    // The attachment's time (30 s) passes with no renewal.
    edge.advance(60);
    edge.handle(crate::station_watch::station_lapsed_book(SITE, 1, None))
        .await
        .unwrap();
    let record = records.record(&site()).await.expect("a record");
    assert_eq!(record.attach, None, "the lapse revoked the key");
    assert!(gate.identify(Arrival::Loopback, Some(&key)).await.is_err());
    assert!(!gate.still_valid(admitted.identity()).await);
    assert!(
        gate.bootstrap(&presented(&Token::from_bytes([1; 32])))
            .await
            .is_err(),
        "a spent bootstrap is not unspent by a lapse"
    );
}
