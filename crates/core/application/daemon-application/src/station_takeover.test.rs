//! The human's takeover of a site's station, over the kernel's real
//! aggregates (`TestEdge`): refused while the holder renews, unless forced,
//! allowed past a lapse, and once per request.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::{CommandBookExt, Payload as _};
use run_launcher::fakes::TestEdge;
use run_ports::{Edge as _, Token, TokenSource};
use station::{StationEvent, StationKind};

use super::{site_status, TakeOver, TakeOverError, TakenOver};
use crate::station_attach::fact_book;
use crate::{station_holder, Liveness, Monotonic, Presented, StationAttach, StationHosts};

const SITE: &str = "host-1";
/// How long a takeover's attachment lasts without a renewal.
const TTL: u32 = 30;

/// Tokens that differ by a counter: each mint is the next.
#[derive(Default)]
struct Counting(AtomicU8);

impl TokenSource for Counting {
    fn mint(&self) -> Token {
        Token::from_bytes([self.0.fetch_add(1, Ordering::SeqCst) + 1; 32])
    }
}

/// A clock a test moves.
#[derive(Clone, Default)]
struct Moved(Arc<Mutex<Duration>>);

impl Moved {
    fn by(&self, seconds: u64) {
        *self.0.lock().unwrap() += Duration::from_secs(seconds);
    }
}

impl Monotonic for Moved {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }
}

/// Hosts that record each token a process is started with, or refuse.
#[derive(Clone, Default)]
struct Spawns {
    started: Arc<Mutex<Vec<Token>>>,
    refuse: bool,
}

impl StationHosts for Spawns {
    fn start(&self, site: &str, token: &Token) -> Result<u32, String> {
        assert_eq!(site, SITE);
        if self.refuse {
            return Err("no process".to_string());
        }
        self.started.lock().unwrap().push(token.clone());
        Ok(777)
    }
}

struct World {
    edge: Arc<TestEdge>,
    clock: Moved,
    liveness: Arc<Liveness>,
    spawns: Spawns,
}

fn world() -> World {
    let clock = Moved::default();
    World {
        edge: Arc::new(TestEdge::new()),
        liveness: Arc::new(Liveness::new(Arc::new(clock.clone()))),
        clock,
        spawns: Spawns::default(),
    }
}

impl World {
    /// The takeover, the daemon having started at `started`.
    fn takeover(&self, started: Option<angzarr_embedded::Timestamp>) -> TakeOver<TestEdge, Spawns> {
        TakeOver::new(
            Arc::clone(&self.edge),
            self.edge.stations(),
            Arc::clone(&self.liveness),
            Arc::new(Counting::default()),
            self.spawns.clone(),
            TTL,
            started,
        )
    }

    /// A station that holds the site at epoch 1 and renews now.
    async fn held_by_a_renewing_station(&self) {
        let attach = StationAttach::new(
            Arc::clone(&self.edge),
            self.edge.stations(),
            Arc::clone(&self.liveness),
            Arc::new(Counting(AtomicU8::new(100))),
            None,
        );
        let bootstrap = Token::from_bytes([0x42; 32]);
        self.edge
            .handle(fact_book(
                SITE,
                station::RecordStationCredential {
                    site: SITE.to_string(),
                    kind: station::StationCredentialKind::Bootstrap,
                    digest: bootstrap.digest().as_bytes().to_vec(),
                },
                station::bootstrap_key(SITE, 1, bootstrap.digest().as_bytes()),
            ))
            .await
            .unwrap();
        attach
            .exchange(Presented {
                site: SITE,
                bootstrap: &bootstrap,
                ttl_seconds: 30,
                kind: StationKind::Host,
                parent: "",
                take_over: false,
                request: "",
            })
            .await
            .unwrap();
        self.liveness.renewed(SITE, &station_holder(SITE, 1));
    }

    /// The site's stream as one book, as a projector is handed it.
    async fn station_book(&self) -> angzarr_embedded::v1::EventBook {
        let cover = angzarr_embedded::v1::Cover {
            domain: station::STATION_DOMAIN.to_string(),
            root: Some(station::station_root(SITE)),
            edition: None,
        };
        let pages = self.edge.events(&cover, 0).await.unwrap();
        angzarr_embedded::v1::EventBook {
            cover: Some(cover),
            pages,
            ..angzarr_embedded::v1::EventBook::default()
        }
    }

    async fn events(&self) -> Vec<StationEvent> {
        let cover = angzarr_embedded::v1::Cover {
            domain: station::STATION_DOMAIN.to_string(),
            root: Some(station::station_root(SITE)),
            edition: None,
        };
        self.edge
            .events(&cover, 0)
            .await
            .unwrap()
            .iter()
            .filter_map(|page| match &page.body {
                Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                    StationEvent::from_any(any).ok()
                }
                _ => None,
            })
            .collect()
    }
}

/// A site nothing holds is taken at once: its bootstrap is recorded, the attach made at epoch 1,
/// and a process started with the attach key, which is not the bootstrap.
#[tokio::test]
async fn test_a_takeover_of_a_free_site_attaches_and_starts_the_process() {
    let w = world();
    let taken = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(
        taken,
        Ok(TakenOver::Started {
            epoch: 1,
            pid: 777,
            ended: None
        })
    );
    let started = w.spawns.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    let status = site_status(&w.edge.stations(), &w.liveness, SITE);
    assert!(status.row.is_some_and(|row| row.live && row.epoch == 1));
}

/// A holder that renews is not taken from without force: the refusal names its epoch, and
/// nothing is recorded or started.
#[tokio::test]
async fn test_a_takeover_of_a_renewing_holder_is_refused_without_force() {
    let w = world();
    w.held_by_a_renewing_station().await;
    let before = w.events().await.len();
    let taken = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(taken, Err(TakeOverError::Held { epoch: 1 }));
    assert_eq!(w.events().await.len(), before, "nothing recorded");
    assert!(
        w.spawns.started.lock().unwrap().is_empty(),
        "nothing started"
    );
}

/// With force a renewing holder is taken from: the old attachment is recorded taken over and
/// revoked, the new one attaches at the next epoch, and the process is started.
#[tokio::test]
async fn test_a_forced_takeover_ends_a_renewing_holder_and_attaches_the_next_epoch() {
    let w = world();
    w.held_by_a_renewing_station().await;
    let taken = w.takeover(None).take_over(SITE, true, "req-1").await;
    assert_eq!(
        taken,
        Ok(TakenOver::Started {
            epoch: 2,
            pid: 777,
            ended: Some(1)
        })
    );
    assert!(w
        .events()
        .await
        .iter()
        .any(|event| matches!(event, StationEvent::StationTakenOver(over) if over.epoch == 1)));
}

/// A holder silent past its time and the daemon's start is replaced without force, as a lapse;
/// before that the aggregate still holds it and the refusal names it.
#[tokio::test]
async fn test_a_takeover_past_a_lapse_needs_no_force_and_before_it_is_refused() {
    let w = world();
    w.held_by_a_renewing_station().await;
    // The daemon restarted: it has heard no one since, so the holder is silent to it.
    let started = Some(w.edge.now());
    let fresh = TakeOver::new(
        Arc::clone(&w.edge),
        w.edge.stations(),
        Arc::new(Liveness::new(Arc::new(w.clock.clone()))),
        Arc::new(Counting::default()),
        w.spawns.clone(),
        TTL,
        started,
    );
    w.edge.advance(5);
    assert_eq!(
        fresh.take_over(SITE, false, "req-1").await,
        Err(TakeOverError::Held { epoch: 1 }),
        "within the daemon's start plus the holder's time"
    );
    w.edge.advance(30);
    assert_eq!(
        fresh.take_over(SITE, false, "req-2").await,
        Ok(TakenOver::Started {
            epoch: 2,
            pid: 777,
            ended: Some(1)
        })
    );
    assert!(w
        .events()
        .await
        .iter()
        .any(|event| matches!(event, StationEvent::StationLapsed(over) if over.epoch == 1)));
}

/// The same request again, once it took effect, is a DUPLICATE answered from the site: its
/// status, not a refusal that the new holder renews (a retry sends the flags of the first), no
/// second process and no second attach.
#[tokio::test]
async fn test_a_takeover_asked_again_after_it_took_effect_answers_the_site_and_does_nothing() {
    let w = world();
    let first = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert!(matches!(first, Ok(TakenOver::Started { epoch: 1, .. })));
    // The station it started renews: an unforced retry would be refused as held, were it new.
    w.liveness.renewed(SITE, &station_holder(SITE, 1));
    let again = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(
        again,
        Ok(TakenOver::Duplicate {
            epoch: 1,
            attached: true
        })
    );
    assert_eq!(w.spawns.started.lock().unwrap().len(), 1, "one process");
    let status = site_status(&w.edge.stations(), &w.liveness, SITE);
    assert_eq!(status.row.map(|row| row.epoch), Some(1), "one attach");
}

/// A takeover the daemon died in before its attach (the bootstrap recorded, nothing attached),
/// retried under the same request on the next daemon, is carried out: nothing in the site says
/// the request took effect, so it is not answered as done.
#[tokio::test]
async fn test_a_takeover_cut_short_before_its_attach_is_completed_by_its_retry() {
    let w = world();
    // What the first attempt recorded before the daemon died: a bootstrap, and nothing after.
    let lost = Token::from_bytes([0x77; 32]);
    w.edge
        .handle(fact_book(
            SITE,
            station::RecordStationCredential {
                site: SITE.to_string(),
                kind: station::StationCredentialKind::Bootstrap,
                digest: lost.digest().as_bytes().to_vec(),
            },
            station::bootstrap_key(SITE, 1, lost.digest().as_bytes()),
        ))
        .await
        .unwrap();
    let retried = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(
        retried,
        Ok(TakenOver::Started {
            epoch: 1,
            pid: 777,
            ended: None
        })
    );
    assert_eq!(w.spawns.started.lock().unwrap().len(), 1, "its process");
}

/// A takeover whose process would not start left its attachment, which names the request: the
/// retry is answered from the site (held at epoch 1, silent until it lapses) and starts none,
/// since the attach key died with the first attempt. A new request takes it after the lapse.
#[tokio::test]
async fn test_a_takeover_cut_short_after_its_attach_is_answered_from_the_site_not_started_twice() {
    let mut w = world();
    w.spawns.refuse = true;
    let first = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(first, Err(TakeOverError::Failed("no process".to_string())));
    w.spawns.refuse = false;
    let retried = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(
        retried,
        Ok(TakenOver::Duplicate {
            epoch: 1,
            attached: true
        })
    );
    assert!(w.spawns.started.lock().unwrap().is_empty());
}

/// The attach key is recorded under the epoch the attach took, which is the one its caller saw
/// plus one, whatever the index says by then: a daemon whose index lags the kernel still keys
/// the takeover's attach key at the new epoch, and the stream holds its digest.
#[tokio::test]
async fn test_a_takeover_keys_its_attach_key_by_the_epoch_it_took_not_by_a_lagging_index() {
    let w = world();
    let first = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert!(matches!(first, Ok(TakenOver::Started { epoch: 1, .. })));
    // An index that has folded only the first attach, as one behind the kernel would.
    let lagging = station_index::StationIndexes::default();
    angzarr_embedded::ProjectorHandler::dispatch(
        &lagging,
        &angzarr_embedded::angzarr_router::hpb::ProjectRequest {
            events: Some(w.station_book().await),
        },
    )
    .await
    .expect("the stream folds");
    let takeover = TakeOver::new(
        Arc::clone(&w.edge),
        lagging,
        Arc::clone(&w.liveness),
        Arc::new(Counting::default()),
        w.spawns.clone(),
        TTL,
        None,
    );
    let second = takeover.take_over(SITE, true, "req-2").await;
    assert!(matches!(second, Ok(TakenOver::Started { epoch: 2, .. })));
    let attach_keys: Vec<u32> = w
        .events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            StationEvent::StationCredentialIssued(issued)
                if issued.kind == station::StationCredentialKind::Attach =>
            {
                Some(issued.epoch)
            }
            _ => None,
        })
        .collect();
    assert_eq!(attach_keys, [1, 2], "each epoch's attach key recorded once");
}

/// A retired site is not taken over.
#[tokio::test]
async fn test_a_takeover_of_a_retired_site_is_refused() {
    let w = world();
    let retire = station::StationCommand::from(station::RetireStation {
        site: SITE.to_string(),
    });
    let cover = angzarr_embedded::v1::Cover {
        domain: station::STATION_DOMAIN.to_string(),
        root: Some(station::station_root(SITE)),
        edition: None,
    };
    w.edge
        .handle(CommandBookExt::command_of(cover, &retire))
        .await
        .unwrap();
    assert_eq!(
        w.takeover(None).take_over(SITE, true, "req-1").await,
        Err(TakeOverError::Retired)
    );
}

/// A process that cannot be started is said, after the attach is recorded: the attachment stands
/// and lapses for want of a renewal, and a later takeover finds the site held until then.
#[tokio::test]
async fn test_a_takeover_whose_process_will_not_start_says_so() {
    let mut w = world();
    w.spawns.refuse = true;
    let taken = w.takeover(None).take_over(SITE, false, "req-1").await;
    assert_eq!(taken, Err(TakeOverError::Failed("no process".to_string())));
}

/// The site's status reads its record and its holder's last renewal: nothing for a site nothing
/// attached to, and the epoch, liveness and time since the last renewal for one held.
#[tokio::test]
async fn test_a_status_reads_the_attachment_and_when_its_holder_last_renewed() {
    let w = world();
    let free = site_status(&w.edge.stations(), &w.liveness, SITE);
    assert!(free.row.is_none() && free.heard_ago.is_none());
    w.held_by_a_renewing_station().await;
    w.clock.by(7);
    let held = site_status(&w.edge.stations(), &w.liveness, SITE);
    assert_eq!(held.row.as_ref().map(|row| row.epoch), Some(1));
    assert_eq!(held.heard_ago, Some(Duration::from_secs(7)));
    assert!(!held.silent);
    w.clock.by(60);
    assert!(site_status(&w.edge.stations(), &w.liveness, SITE).silent);
}
