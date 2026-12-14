//! A site's attachment through the kernel (`Harness`, over an in-memory
//! store), as the binary drives it.

#![allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#![allow(
    clippy::result_large_err,
    reason = "the generated `Failed` a decision answers is not ours to box"
)]

use std::collections::BTreeMap;

use angzarr_embedded::markup::{DomainMessage, TypedRefusal};
use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{Cover, EventPage, FactOrigin, ReferenceBook};
use angzarr_embedded::{
    Answer, Any, Handled, Kernel, OnRetryable, Payload, ReferenceBookExt, Registry,
};
use coded_diagnostic::{Arg, Diagnostic};

use crate::{
    station_root, AttachStation, RecordStationCredential, ReportRelease, RetireStation, Station,
    StationAggregate, StationAttached, StationCommand, StationCredentialIssued,
    StationCredentialKind, StationCredentialRevoked, StationEvent, StationKind, StationRejection,
    StationReleased, StationRetired, DIGEST_LEN, STATION_DOMAIN,
};

const SITE: &str = "host-1";

type Said = (String, BTreeMap<String, String>);

fn cover() -> Cover {
    Cover {
        aggregate: STATION_DOMAIN.to_string(),
        root: Some(station_root(SITE)),
        edition: None,
    }
}

fn said(diagnostic: &dyn Diagnostic) -> Said {
    let args = diagnostic
        .args()
        .into_iter()
        .map(|(name, arg)| {
            let text = match arg {
                Arg::Int(n) => n.to_string(),
                Arg::Uint(n) => n.to_string(),
                Arg::Str(s) => s,
                Arg::Nested(cause) => cause.code().to_string(),
            };
            (name.to_string(), text)
        })
        .collect();
    (diagnostic.code().to_string(), args)
}

/// A fact as the listener delivers one: a Fact body with its derived
/// `external_id`.
fn fact_book(fact: impl DomainMessage, external_id: &str) -> ReferenceBook {
    ReferenceBook::fact(
        cover(),
        Any::from_msg(&fact.to_wire()).unwrap(),
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

/// The station aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::Station<StationAggregate>;

/// The domain event a page carries.
fn event_any(page: &EventPage) -> &Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

struct Site {
    harness: Harness<Adapter>,
    /// The one clock the stream's commands and facts are sampled from, in order: the
    /// harness is handed it before each of its steps.
    clock: Samples,
}

impl Site {
    fn new() -> Site {
        let mut registry = Registry::new();
        crate::register_station(&mut registry, StationAggregate::default).unwrap();
        Site {
            harness: Harness::new(registry, cover()).with_samples(Samples::starting_at(100)),
            clock: Samples::starting_at(100),
        }
    }

    /// One step of the harness on the shared clock.
    fn step<R>(&mut self, step: impl FnOnce(&mut Harness<Adapter>) -> R) -> R {
        let idle = Harness::new(Registry::new(), cover());
        let harness = std::mem::replace(&mut self.harness, idle);
        self.harness = harness.with_samples(self.clock.clone());
        let done = step(&mut self.harness);
        self.clock.next_sample();
        done
    }

    /// `book` recorded through the kernel at the next fact sample.
    fn record(&mut self, book: ReferenceBook) -> Handled {
        let sampled = self.clock.next_sample();
        let kernel = Kernel::new(self.harness.registry()).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        block_on_ready(kernel.record::<Adapter, _>(self.harness.store(), book, &sampled))
            .expect("a fact is never refused")
    }

    /// A site whose bootstrap `d1` is issued, as its launcher records it.
    fn launched() -> Site {
        let mut site = Site::new();
        site.bootstrap(D1);
        site
    }

    fn command(&mut self, command: impl Into<StationCommand>) -> Result<Vec<StationEvent>, Said> {
        let before = self.harness.pages().len();
        match self.step(|harness| harness.when(command).handled()) {
            Ok(Answer::Accepted(Handled::Applied(_))) => Ok(self.harness.pages()[before..]
                .iter()
                .map(|page| StationEvent::from_any(event_any(page)).expect("an event of ours"))
                .collect()),
            Ok(Answer::Refused(rejected)) => {
                let typed = rejected
                    .rejection::<TypedRefusal>()
                    .expect("a typed refusal");
                let rejection = StationRejection::try_from(typed).expect("one of this domain's");
                Err(said(&rejection))
            }
            other => panic!("not a rejection: {other:?}"),
        }
    }

    /// The events a fact records (a key used twice is a DUPLICATE, which this
    /// refuses: [`Site::is_duplicate`] asks for it).
    fn fact(&mut self, fact: impl DomainMessage, key: &str) -> Vec<StationEvent> {
        match self.record(fact_book(fact, key)) {
            Handled::Applied(recorded) => recorded
                .books()
                .iter()
                .filter(|book| book.cover.as_ref() == Some(&cover()))
                .flat_map(|book| &book.pages)
                .map(|page| StationEvent::from_any(event_any(page)).expect("an event of ours"))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn is_duplicate(&mut self, fact: impl DomainMessage, key: &str) -> bool {
        matches!(self.record(fact_book(fact, key)), Handled::Duplicate(..))
    }

    /// The bootstrap digest the launcher records.
    fn bootstrap(&mut self, digest: &[u8]) -> Vec<StationEvent> {
        self.fact(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Bootstrap,
                digest: digest.to_vec(),
            },
            &crate::bootstrap_key(SITE, digest),
        )
    }

    /// The attach key digest for the attachment held.
    fn attach_key(&mut self, digest: &[u8]) -> Vec<StationEvent> {
        self.fact(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Attach,
                digest: digest.to_vec(),
            },
            &crate::attach_key(SITE, digest),
        )
    }

    fn state(&self) -> Station {
        self.harness.state().state().clone()
    }

    fn event_count(&self) -> usize {
        self.harness.pages().len()
    }
}

const D1: &[u8] = &[1; DIGEST_LEN];
const D2: &[u8] = &[2; DIGEST_LEN];
const KEY1: &[u8] = &[9; DIGEST_LEN];

fn attach(proof: &[u8]) -> AttachStation {
    AttachStation {
        site: SITE.to_string(),
        proof: proof.to_vec(),
        kind: StationKind::Host,
        parent: String::new(),
    }
}

fn attached() -> StationEvent {
    StationEvent::StationAttached(StationAttached {
        site: SITE.to_string(),
        kind: StationKind::Host,
        parent: String::new(),
    })
}

fn revoked() -> StationEvent {
    StationEvent::StationCredentialRevoked(StationCredentialRevoked {
        site: SITE.to_string(),
    })
}

fn release() -> ReportRelease {
    ReportRelease {
        site: SITE.to_string(),
    }
}

/// A site with a station attached.
fn held() -> Site {
    let mut site = Site::launched();
    site.command(attach(D1)).unwrap();
    site
}

fn code(refused: Result<Vec<StationEvent>, Said>) -> String {
    refused.expect_err("a refusal").0
}

// ---------------------------------------------------------------- credentials

/// A bootstrap digest is recorded, folds into the state unspent, and is not recorded again under
/// its own key or when it is the unspent one already.
#[test]
fn a_bootstrap_is_recorded_once_and_folds_unspent() {
    let mut site = Site::new();
    assert_eq!(
        site.bootstrap(D1),
        [StationEvent::StationCredentialIssued(
            StationCredentialIssued {
                site: SITE.to_string(),
                kind: StationCredentialKind::Bootstrap,
                digest: D1.to_vec(),
            }
        )]
    );
    assert!(site.state().bootstrap_unspent());
    assert!(
        site.fact(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Bootstrap,
                digest: D1.to_vec(),
            },
            "another-key"
        )
        .is_empty(),
        "the unspent bootstrap again records nothing"
    );
    assert!(
        site.is_duplicate(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Bootstrap,
                digest: D1.to_vec(),
            },
            &crate::bootstrap_key(SITE, D1)
        ),
        "the same key again is a DUPLICATE"
    );
}

/// A launch that died before attaching leaves an unspent bootstrap: the relaunch's own replaces
/// it, the lost one buys nothing, and the relaunch attaches.
#[test]
fn a_new_bootstrap_replaces_an_unspent_one_so_a_dead_launch_wedges_nothing() {
    let mut site = Site::launched();
    assert_eq!(
        site.bootstrap(D2).len(),
        1,
        "a second bootstrap is recorded"
    );
    assert_eq!(site.state().bootstrap_digest, D2);
    assert!(site.state().bootstrap_unspent());
    assert_eq!(
        code(site.command(attach(D1))),
        "station-bootstrap-invalid",
        "the replaced bootstrap buys nothing"
    );
    assert_eq!(site.command(attach(D2)), Ok(vec![attached()]));
    assert!(!site.state().bootstrap_unspent());
}

/// Only a SHA-256 digest is ever recorded: a credential of another length records nothing.
#[test]
fn a_credential_that_is_no_digest_records_nothing() {
    let mut site = Site::new();
    assert!(site.bootstrap(b"a token, not its digest").is_empty());
    assert!(!site.state().bootstrap_unspent());
}

/// An attach key is recorded once per attach, while the attachment is held, and a release
/// revokes it.
#[test]
fn an_attach_key_is_recorded_once_per_attach_while_the_attachment_is_held() {
    let mut site = Site::launched();
    assert!(site.attach_key(KEY1).is_empty(), "nothing is attached yet");
    site.command(attach(D1)).unwrap();
    assert_eq!(site.attach_key(KEY1).len(), 1);
    assert_eq!(site.state().attach_digest, KEY1);
    assert!(site.attach_key(D2).is_empty(), "once per attach");

    site.fact(release(), "station:host-1:released:1");
    assert_eq!(site.state().attach_digest, Vec::<u8>::new(), "revoked");
    assert!(
        site.attach_key(&[7; DIGEST_LEN]).is_empty(),
        "not after the release"
    );
}

// -------------------------------------------------------------------- attach

/// T1: two stations launched with one bootstrap attach at once. The stream orders them: exactly
/// one wins, and the other finds the bootstrap spent.
#[test]
fn two_attaches_at_once_have_exactly_one_winner() {
    let mut site = Site::launched();
    assert_eq!(site.command(attach(D1)), Ok(vec![attached()]));
    assert_eq!(code(site.command(attach(D1))), "station-bootstrap-invalid");
    assert_eq!(site.event_count(), 2, "the bootstrap and one attach");
    assert!(site.state().attached);
}

/// Attaching spends the bootstrap, and the attachment's kind and parent travel on the event.
#[test]
fn an_attach_spends_the_bootstrap_and_carries_kind_and_parent() {
    let mut site = Site::launched();
    let events = site
        .command(AttachStation {
            kind: StationKind::Container,
            parent: "host-0".to_string(),
            ..attach(D1)
        })
        .unwrap();
    assert_eq!(
        events,
        [StationEvent::StationAttached(StationAttached {
            site: SITE.to_string(),
            kind: StationKind::Container,
            parent: "host-0".to_string(),
        })]
    );
    let state = site.state();
    assert!(!state.bootstrap_unspent());
    assert_eq!(state.site, SITE);
}

/// A proof that is no unspent bootstrap's digest attaches nothing: wrong, none issued, or spent.
#[test]
fn a_proof_that_is_not_an_unspent_bootstraps_digest_is_refused() {
    let mut none = Site::new();
    assert_eq!(code(none.command(attach(D1))), "station-bootstrap-invalid");
    let mut wrong = Site::launched();
    assert_eq!(code(wrong.command(attach(D2))), "station-bootstrap-invalid");
    assert!(!wrong.state().attached);
    let mut spent = held();
    assert_eq!(code(spent.command(attach(D1))), "station-bootstrap-invalid");
}

/// A retired site is refused every attach.
#[test]
fn a_retired_site_is_refused() {
    let mut site = Site::launched();
    site.command(RetireStation {
        site: SITE.to_string(),
    })
    .unwrap();
    assert_eq!(
        site.command(attach(D1)),
        Err((
            "station-site-retired".to_string(),
            BTreeMap::from([("site".to_string(), SITE.to_string())])
        ))
    );
}

/// The station that attaches holds the site's lock, so an attachment still recorded is its dead
/// predecessor's: a station killed without a release leaves `attached` behind, and the next
/// station's attach (on its own fresh bootstrap) replaces it and its attach key.
#[test]
fn an_attach_over_a_dead_holders_record_replaces_it_and_its_key() {
    let mut site = held();
    site.attach_key(KEY1);
    assert_eq!(site.state().attach_digest, KEY1);
    site.bootstrap(D2);
    assert_eq!(site.command(attach(D2)), Ok(vec![attached()]));
    let state = site.state();
    assert!(state.attached, "the new station holds the site");
    assert!(
        state.attach_digest.is_empty(),
        "the dead holder's key admits nothing"
    );
    assert_eq!(
        site.attach_key(D2).len(),
        1,
        "the new station's key is recorded"
    );
}

// ------------------------------------------------------------------- release

/// A station's departure records its release and revokes its credential; one recorded while none
/// is held, or twice under one key, records nothing more.
#[test]
fn a_release_ends_the_attachment_once() {
    let mut idle = Site::launched();
    assert!(idle.fact(release(), "station:host-1:released:0").is_empty());
    let mut site = held();
    assert_eq!(
        site.fact(release(), "station:host-1:released:1"),
        [
            StationEvent::StationReleased(StationReleased {
                site: SITE.to_string(),
            }),
            revoked()
        ]
    );
    assert!(!site.state().attached);
    assert!(site.is_duplicate(release(), "station:host-1:released:1"));
    assert!(
        site.fact(release(), "station:host-1:released:2").is_empty(),
        "nothing is held to release again"
    );
}

// -------------------------------------------------------------------- retire

/// Retiring a site revokes a live attachment and closes the site; retiring again records
/// nothing, and no credential is recorded for a retired site.
#[test]
fn a_retired_site_is_closed_and_retiring_it_again_records_nothing() {
    let mut site = held();
    let retire = || RetireStation {
        site: SITE.to_string(),
    };
    assert_eq!(
        site.command(retire()).unwrap(),
        [
            revoked(),
            StationEvent::StationRetired(StationRetired {
                site: SITE.to_string()
            })
        ]
    );
    let state = site.state();
    assert!(state.retired && !state.attached);
    assert!(site.command(retire()).unwrap().is_empty());
    assert!(site.bootstrap(D2).is_empty());
    assert!(site.attach_key(KEY1).is_empty());
}

/// A site retired before any station attached records only its retirement.
#[test]
fn retiring_a_site_nothing_attached_to_records_only_the_retirement() {
    let mut site = Site::new();
    assert_eq!(
        site.command(RetireStation {
            site: SITE.to_string()
        })
        .unwrap(),
        [StationEvent::StationRetired(StationRetired {
            site: SITE.to_string()
        })]
    );
}

// ------------------------------------------------------------------ snapshot

/// The snapshot holds every field of the folded attachment: restored into a fresh aggregate it
/// is the same state.
#[test]
fn a_snapshot_restores_the_folded_attachment() {
    let mut site = held();
    site.attach_key(KEY1);
    let aggregate = site.harness.state().0;
    let anchor = crate::domain::Station::snapshot(&aggregate).expect("a snapshot");
    let mut restored = StationAggregate::default();
    crate::domain::Station::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), aggregate.state());
    assert!(restored.state().attached);
}
