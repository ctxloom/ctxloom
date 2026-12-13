//! A site's attachment through the kernel (`Harness`, over an in-memory
//! store), as the binary drives it. Each command is stamped one second after
//! the last, from 101, so a lapse's fence is forced by the time a test
//! gives the attachment and the daemon start it names.

use std::collections::BTreeMap;

use angzarr_embedded::markup::{DomainMessage, Snapshots};
use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, Failure, Handled, Registry, Timestamp};
use coded_diagnostic::{Arg, Diagnostic};

use crate::{
    station_root, AttachStation, RecordLapse, RecordStationCredential, ReportRelease,
    RetireStation, Station, StationAggregate, StationAttached, StationCommand,
    StationCredentialIssued, StationCredentialKind, StationCredentialRevoked, StationEvent,
    StationKind, StationLapsed, StationRejection, StationReleased, StationRetired,
    StationTakenOver, DIGEST_LEN, STATION_DOMAIN,
};

const SITE: &str = "host-1";

type Said = (String, BTreeMap<String, String>);

fn cover() -> Cover {
    Cover {
        domain: STATION_DOMAIN.to_string(),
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
fn fact_book(fact: impl DomainMessage, external_id: &str) -> CommandBook {
    CommandBook {
        cover: Some(cover()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                origin: Some(FactOrigin {
                    external_id: external_id.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

struct Site {
    harness: Harness<StationAggregate>,
}

impl Site {
    fn new() -> Site {
        let mut registry = Registry::new();
        registry
            .aggregate::<StationAggregate>(StationAggregate::default)
            .unwrap();
        Site {
            harness: Harness::new(registry, cover()).with_samples(Samples::starting_at(100)),
        }
    }

    /// A site whose bootstrap `d1` is issued, as its launcher records it.
    fn launched() -> Site {
        let mut site = Site::new();
        site.bootstrap(1, D1);
        site
    }

    fn command(&mut self, command: impl Into<StationCommand>) -> Result<Vec<StationEvent>, Said> {
        match self.harness.when(command).result() {
            Ok(events) => Ok(events),
            Err(Failure::Rejected(rejected)) => {
                let typed = rejected
                    .rejection::<angzarr_embedded::markup::TypedRefusal>()
                    .expect("a typed refusal");
                let rejection = StationRejection::try_from(typed).expect("one of this domain's");
                Err(said(&rejection))
            }
            Err(other) => panic!("not a rejection: {other:?}"),
        }
    }

    /// The events a fact records (a key used twice is a DUPLICATE, which this
    /// refuses: [`Site::is_duplicate`] asks for it).
    fn fact(&mut self, fact: impl DomainMessage, key: &str) -> Vec<StationEvent> {
        self.harness.when_book(fact_book(fact, key)).events()
    }

    fn is_duplicate(&mut self, fact: impl DomainMessage, key: &str) -> bool {
        matches!(
            self.harness
                .when_book(fact_book(fact, key))
                .handled()
                .unwrap(),
            Handled::Duplicate(..)
        )
    }

    /// The bootstrap digest the launcher records for the attach at `epoch`.
    fn bootstrap(&mut self, epoch: u32, digest: &[u8]) -> Vec<StationEvent> {
        self.fact(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Bootstrap,
                digest: digest.to_vec(),
            },
            &crate::bootstrap_key(SITE, epoch, digest),
        )
    }

    /// The attach key digest for the attachment held at `epoch`.
    fn attach_key(&mut self, epoch: u32, digest: &[u8]) -> Vec<StationEvent> {
        self.fact(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Attach,
                digest: digest.to_vec(),
            },
            &format!("station:{SITE}:{epoch}:attach"),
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

fn attach(proof: &[u8], seen_epoch: u32, ttl_seconds: u32) -> AttachStation {
    AttachStation {
        site: SITE.to_string(),
        proof: proof.to_vec(),
        ttl_seconds,
        kind: StationKind::Host,
        parent: String::new(),
        seen_epoch,
        holder_silent: false,
        take_over: false,
        daemon_started: None,
        request: String::new(),
    }
}

fn attached(epoch: u32, ttl_seconds: u32) -> StationEvent {
    StationEvent::StationAttached(StationAttached {
        site: SITE.to_string(),
        epoch,
        ttl_seconds,
        kind: StationKind::Host,
        parent: String::new(),
        request: String::new(),
    })
}

fn revoked(epoch: u32) -> StationEvent {
    StationEvent::StationCredentialRevoked(StationCredentialRevoked {
        site: SITE.to_string(),
        epoch,
    })
}

fn lapsed_event(epoch: u32) -> StationEvent {
    StationEvent::StationLapsed(StationLapsed {
        site: SITE.to_string(),
        epoch,
    })
}

fn lapse(epoch: u32, daemon_started: Option<i64>) -> RecordLapse {
    RecordLapse {
        site: SITE.to_string(),
        epoch,
        daemon_started: daemon_started.map(|seconds| Timestamp { seconds, nanos: 0 }),
    }
}

fn release(epoch: u32) -> ReportRelease {
    ReportRelease {
        site: SITE.to_string(),
        epoch,
    }
}

/// A site with a station attached at epoch 1, whose time is `ttl` seconds.
fn held(ttl: u32) -> Site {
    let mut site = Site::launched();
    site.command(attach(D1, 0, ttl)).unwrap();
    site
}

fn code(refused: Result<Vec<StationEvent>, Said>) -> String {
    refused.expect_err("a refusal").0
}

// ---------------------------------------------------------------- credentials

/// A bootstrap digest is recorded, folds into the state with the epoch it buys, and is not
/// recorded again under its own key or when it is the unspent one already.
#[test]
fn a_bootstrap_is_recorded_once_and_folds_unspent() {
    let mut site = Site::new();
    assert_eq!(
        site.bootstrap(1, D1),
        [StationEvent::StationCredentialIssued(
            StationCredentialIssued {
                site: SITE.to_string(),
                epoch: 1,
                kind: StationCredentialKind::Bootstrap,
                digest: D1.to_vec(),
            }
        )]
    );
    assert!(site.state().bootstrap_unspent());
    assert!(
        site.bootstrap(9, D1).is_empty(),
        "the unspent bootstrap again records nothing"
    );
    assert!(
        site.is_duplicate(
            RecordStationCredential {
                site: SITE.to_string(),
                kind: StationCredentialKind::Bootstrap,
                digest: D1.to_vec(),
            },
            &crate::bootstrap_key(SITE, 1, D1)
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
        site.bootstrap(1, D2).len(),
        1,
        "a second bootstrap for the same epoch is recorded"
    );
    assert_eq!(site.state().bootstrap_digest, D2);
    assert!(site.state().bootstrap_unspent());
    assert_eq!(
        code(site.command(attach(D1, 0, 30))),
        "station-bootstrap-invalid",
        "the replaced bootstrap buys nothing"
    );
    assert_eq!(site.command(attach(D2, 0, 30)), Ok(vec![attached(1, 30)]));
    assert!(!site.state().bootstrap_unspent());
}

/// Only a SHA-256 digest is ever recorded: a credential of another length records nothing.
#[test]
fn a_credential_that_is_no_digest_records_nothing() {
    let mut site = Site::new();
    assert!(site.bootstrap(1, b"a token, not its digest").is_empty());
    assert!(!site.state().bootstrap_unspent());
}

/// An attach key is recorded once per epoch, while that epoch's attachment is held, and the next
/// epoch takes another.
#[test]
fn an_attach_key_is_recorded_once_per_epoch_while_the_attachment_is_held() {
    let mut site = Site::launched();
    assert!(
        site.attach_key(0, KEY1).is_empty(),
        "nothing is attached yet"
    );
    site.command(attach(D1, 0, 1)).unwrap();
    assert_eq!(site.attach_key(1, KEY1).len(), 1);
    assert_eq!(site.state().attach_digest, KEY1);
    assert!(site.attach_key(91, D2).is_empty(), "once per epoch");

    site.fact(lapse(1, None), "station:host-1:1:lapsed");
    assert_eq!(site.state().attach_digest, Vec::<u8>::new(), "revoked");
    assert!(site.attach_key(92, KEY1).is_empty(), "not after the lapse");
}

// -------------------------------------------------------------------- attach

/// T1: two stations launched with one bootstrap attach at once. The stream orders them: exactly
/// one wins epoch 1, and the other finds the site held.
#[test]
fn two_attaches_at_once_have_exactly_one_winner() {
    let mut site = Site::launched();
    assert_eq!(site.command(attach(D1, 0, 30)), Ok(vec![attached(1, 30)]));
    let loser = site.command(attach(D1, 0, 30));
    assert_eq!(
        loser,
        Err((
            "station-held".to_string(),
            BTreeMap::from([("epoch".to_string(), "1".to_string())])
        ))
    );
    assert_eq!(site.event_count(), 2, "the bootstrap and one attach");
    let state = site.state();
    assert_eq!((state.epoch, state.attached), (1, true));
}

/// Attaching spends the bootstrap, and the attachment's kind and parent travel on the event.
#[test]
fn an_attach_spends_the_bootstrap_and_carries_kind_and_parent() {
    let mut site = Site::launched();
    let events = site
        .command(AttachStation {
            kind: StationKind::Container,
            parent: "host-0".to_string(),
            ..attach(D1, 0, 30)
        })
        .unwrap();
    assert_eq!(
        events,
        [StationEvent::StationAttached(StationAttached {
            site: SITE.to_string(),
            epoch: 1,
            ttl_seconds: 30,
            kind: StationKind::Container,
            parent: "host-0".to_string(),
            request: String::new(),
        })]
    );
    let state = site.state();
    assert!(!state.bootstrap_unspent());
    assert_eq!((state.ttl_seconds, state.site.as_str()), (30, SITE));
    assert_eq!(
        state.expires,
        Some(Timestamp {
            seconds: 102 + 30,
            nanos: 0
        })
    );
}

/// A proof that is no unspent bootstrap's digest attaches nothing: wrong, none issued, or spent.
#[test]
fn a_proof_that_is_not_an_unspent_bootstraps_digest_is_refused() {
    let mut none = Site::new();
    assert_eq!(
        code(none.command(attach(D1, 0, 30))),
        "station-bootstrap-invalid"
    );

    let mut wrong = Site::launched();
    assert_eq!(
        code(wrong.command(attach(D2, 0, 30))),
        "station-bootstrap-invalid"
    );
    assert_eq!(wrong.state().epoch, 0);

    let mut spent = held(1);
    spent.fact(lapse(1, None), "station:host-1:1:lapsed");
    assert_eq!(
        code(spent.command(attach(D1, 1, 30))),
        "station-bootstrap-invalid",
        "the spent bootstrap buys nothing twice"
    );
}

/// An attachment with no time to live is refused, as is any attach to a retired site.
#[test]
fn a_zero_ttl_and_a_retired_site_are_refused() {
    let mut site = Site::launched();
    assert_eq!(code(site.command(attach(D1, 0, 0))), "station-ttl-invalid");
    assert!(
        site.state().bootstrap_unspent(),
        "the refused attach spent nothing"
    );
    site.command(RetireStation {
        site: SITE.to_string(),
    })
    .unwrap();
    assert_eq!(
        code(site.command(attach(D1, 0, 30))),
        "station-site-retired"
    );
}

/// An attach decided on another epoch than the site's is refused as stale, naming both, whether
/// the view was behind or ahead.
#[test]
fn an_attach_decided_on_a_stale_epoch_is_refused() {
    let mut site = Site::launched();
    let refused = site.command(attach(D1, 5, 30)).unwrap_err();
    assert_eq!(
        refused,
        (
            "station-stale-epoch".to_string(),
            BTreeMap::from([
                ("seen".to_string(), "5".to_string()),
                ("current".to_string(), "0".to_string())
            ])
        )
    );

    let mut after = held(1);
    after.fact(lapse(1, None), "station:host-1:1:lapsed");
    after.bootstrap(2, D2);
    assert_eq!(
        code(after.command(attach(D2, 0, 30))),
        "station-stale-epoch",
        "a view from before the first attachment"
    );
    assert_eq!(after.state().epoch, 1);
    assert_eq!(after.command(attach(D2, 1, 30)), Ok(vec![attached(2, 30)]));
}

/// A station may attach again at the next epoch once the attachment lapsed or was released.
#[test]
fn the_epoch_rises_by_one_on_each_attach() {
    let mut site = held(1);
    site.fact(lapse(1, None), "station:host-1:1:lapsed");
    site.bootstrap(2, D2);
    assert_eq!(site.command(attach(D2, 1, 30)), Ok(vec![attached(2, 30)]));
    site.fact(release(2), "station:host-1:2:released");
    site.bootstrap(3, D1);
    assert_eq!(site.command(attach(D1, 2, 30)), Ok(vec![attached(3, 30)]));
    assert_eq!(site.state().epoch, 3);
}

// --------------------------------------------------------------------- lapse

/// T2: a lapse past the attachment's time records the lapse and revokes its credential, once.
#[test]
fn a_lapse_past_the_time_lapses_the_attachment_and_revokes_its_credential() {
    let mut site = held(1);
    site.attach_key(1, KEY1);
    let events = site.fact(lapse(1, None), "station:host-1:1:lapsed");
    assert_eq!(events, [lapsed_event(1), revoked(1)]);
    let state = site.state();
    assert!(!state.attached);
    assert_eq!(state.attach_digest, Vec::<u8>::new());
    assert!(
        site.is_duplicate(lapse(1, None), "station:host-1:1:lapsed"),
        "the keyed lapse again is a DUPLICATE"
    );
    assert!(
        site.fact(lapse(1, None), "station:host-1:1:lapsed-again")
            .is_empty(),
        "and under another key it records nothing"
    );
}

/// A lapse recorded before the attachment's expiry records nothing: the holder has time left.
#[test]
fn a_lapse_before_the_expiry_records_nothing() {
    let mut site = held(30);
    assert!(site
        .fact(lapse(1, None), "station:host-1:1:lapsed")
        .is_empty());
    assert!(site.state().attached);
}

/// A lapse before the recording daemon's start plus the time records nothing, even when the
/// attachment itself has expired: a restarted daemon heard no renewal, and gives the holder a
/// full time. Recorded at or after that bound it lapses.
#[test]
fn a_lapse_is_fenced_by_the_daemons_start_plus_the_time() {
    let mut site = held(1);
    // Attached at 102, expiring 103. The daemon started at 103: its bound is 104; this lapse is
    // stamped 103.
    assert!(site
        .fact(lapse(1, Some(103)), "station:host-1:1:lapsed")
        .is_empty());
    assert!(site.state().attached);
    // Stamped 104: the bound exactly.
    assert_eq!(
        site.fact(lapse(1, Some(103)), "station:host-1:1:lapsed-due"),
        [lapsed_event(1), revoked(1)]
    );
}

/// A lapse of an epoch that is not the current attachment's records nothing: the attachment it
/// names is gone, taken over, or not yet made.
#[test]
fn a_lapse_for_a_stale_epoch_records_nothing() {
    let mut site = held(1);
    assert!(site
        .fact(lapse(2, None), "station:host-1:2:lapsed")
        .is_empty());
    site.fact(lapse(1, None), "station:host-1:1:lapsed");
    site.bootstrap(2, D2);
    site.command(attach(D2, 1, 1)).unwrap();
    assert!(
        site.fact(lapse(1, None), "station:host-1:1:lapsed-late")
            .is_empty(),
        "epoch 1's lapse cannot end epoch 2's attachment"
    );
    assert!(site.state().attached);
}

/// A lapse of a released attachment, or of a site nothing attached to, records nothing.
#[test]
fn a_lapse_after_a_release_or_before_any_attach_records_nothing() {
    let mut site = held(1);
    site.fact(release(1), "station:host-1:1:released");
    assert!(site
        .fact(lapse(1, None), "station:host-1:1:lapsed")
        .is_empty());
    assert!(Site::new()
        .fact(lapse(1, None), "station:host-1:1:lapsed")
        .is_empty());
}

// ------------------------------------------------------------------- release

/// A station's clean exit records its release and revokes its credential; a release naming
/// another epoch, or recorded twice, records nothing more.
#[test]
fn a_release_ends_the_attachment_once_and_only_at_its_epoch() {
    let mut site = held(30);
    assert!(site
        .fact(release(2), "station:host-1:2:released")
        .is_empty());
    assert_eq!(
        site.fact(release(1), "station:host-1:1:released"),
        [
            StationEvent::StationReleased(StationReleased {
                site: SITE.to_string(),
                epoch: 1,
            }),
            revoked(1)
        ]
    );
    assert!(!site.state().attached);
    assert!(site.is_duplicate(release(1), "station:host-1:1:released"));
}

// ------------------------------------------------------------------ takeover

/// T3: the human takes the attachment over: the old epoch is marked taken, its credential
/// revoked, and the next epoch attached, in one decision. The old holder's lapse can no longer
/// end the new attachment.
#[test]
fn a_takeover_revokes_the_old_attachment_and_attaches_the_next_epoch() {
    let mut site = held(30);
    site.attach_key(1, KEY1);
    site.bootstrap(2, D2);
    let events = site
        .command(AttachStation {
            take_over: true,
            ..attach(D2, 1, 30)
        })
        .unwrap();
    assert_eq!(
        events,
        [
            StationEvent::StationTakenOver(StationTakenOver {
                site: SITE.to_string(),
                epoch: 1,
            }),
            revoked(1),
            attached(2, 30),
        ]
    );
    let state = site.state();
    assert_eq!((state.epoch, state.attached), (2, true));
    assert_eq!(
        state.attach_digest,
        Vec::<u8>::new(),
        "the new epoch has no key yet"
    );
    assert!(site
        .fact(lapse(1, None), "station:host-1:1:lapsed")
        .is_empty());
}

/// A takeover decided on a stale view is refused, and a plain attach never takes a held site.
#[test]
fn a_takeover_needs_the_epoch_it_saw_and_a_plain_attach_never_takes_over() {
    let mut site = held(30);
    site.bootstrap(2, D2);
    assert_eq!(
        code(site.command(AttachStation {
            take_over: true,
            ..attach(D2, 0, 30)
        })),
        "station-stale-epoch"
    );
    assert_eq!(code(site.command(attach(D2, 1, 30))), "station-held");
    assert_eq!(site.state().epoch, 1);
}

/// A takeover still needs the bootstrap of the station taking over.
#[test]
fn a_takeover_with_no_bootstrap_is_refused() {
    let mut site = held(30);
    assert_eq!(
        code(site.command(AttachStation {
            take_over: true,
            ..attach(D2, 1, 30)
        })),
        "station-bootstrap-invalid"
    );
    assert!(site.state().attached);
}

/// The daemon found the holder silent past its ttl before recording its lapse: the attach
/// carries that as evidence, the old attachment lapses in the same decision, and the next epoch
/// attaches. The lapse is never decided from state.
#[test]
fn an_attach_over_a_silent_holder_lapses_it_and_attaches_the_next_epoch() {
    let mut site = held(1);
    site.bootstrap(2, D2);
    let events = site
        .command(AttachStation {
            holder_silent: true,
            daemon_started: Some(Timestamp {
                seconds: 0,
                nanos: 0,
            }),
            ..attach(D2, 1, 30)
        })
        .unwrap();
    assert_eq!(events, [lapsed_event(1), revoked(1), attached(2, 30)]);
    assert_eq!(site.state().epoch, 2);
}

/// Evidence that the holder is silent without the start of the daemon that found it so is
/// refused, whatever the time: renewals never move the expiry, so the first expiry alone would
/// let any silent attach evict a holder that renewed a moment ago.
#[test]
fn an_attach_over_a_silent_holder_without_the_daemons_start_is_refused() {
    let mut site = held(1);
    site.bootstrap(2, D2);
    assert_eq!(
        code(site.command(AttachStation {
            holder_silent: true,
            ..attach(D2, 1, 30)
        })),
        "station-daemon-start-missing"
    );
    assert!(site.state().attached);
}

/// A holder is silent only past the attachment's expiry: evidence of silence before it ends
/// nothing, and the site is held.
#[test]
fn a_silent_holder_is_not_evicted_before_its_attachment_expires() {
    let mut site = held(30);
    site.bootstrap(2, D2);
    assert_eq!(
        code(site.command(AttachStation {
            holder_silent: true,
            daemon_started: Some(Timestamp {
                seconds: 0,
                nanos: 0,
            }),
            ..attach(D2, 1, 30)
        })),
        "station-held"
    );
    assert!(site.state().attached);
}

/// A restarted daemon has heard no renewal and sees every holder silent: an attach carrying its
/// start does not evict a holder before that start plus the attachment's time, however long ago
/// the attachment expired. The same fence as `RecordLapse`'s.
#[test]
fn a_silent_holder_is_not_evicted_within_the_time_after_the_daemons_start() {
    let mut site = held(1);
    site.bootstrap(2, D2);
    let started_far_ahead = AttachStation {
        holder_silent: true,
        daemon_started: Some(Timestamp {
            seconds: 1_000_000,
            nanos: 0,
        }),
        ..attach(D2, 1, 30)
    };
    assert_eq!(code(site.command(started_far_ahead)), "station-held");
    let (state, expected) = (site.state(), (1, true));
    assert_eq!(
        (state.epoch, state.attached),
        expected,
        "still held at epoch 1"
    );
}

// -------------------------------------------------------------------- retire

/// Retiring a site revokes a live attachment and closes the site; retiring again records
/// nothing, and no credential is recorded for a retired site.
#[test]
fn a_retired_site_is_closed_and_retiring_it_again_records_nothing() {
    let mut site = held(30);
    let retire = || RetireStation {
        site: SITE.to_string(),
    };
    assert_eq!(
        site.command(retire()).unwrap(),
        [
            revoked(1),
            StationEvent::StationRetired(StationRetired {
                site: SITE.to_string()
            })
        ]
    );
    let state = site.state();
    assert!(state.retired && !state.attached);
    assert!(site.command(retire()).unwrap().is_empty());
    assert!(site.bootstrap(2, D2).is_empty());
    assert!(site.attach_key(1, KEY1).is_empty());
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
    let mut site = held(30);
    site.attach_key(1, KEY1);
    let aggregate = site.harness.state().clone();
    let anchor = aggregate.snapshot().expect("a snapshot");
    let mut restored = StationAggregate::default();
    restored.restore(anchor).unwrap();
    assert_eq!(restored.state(), aggregate.state());
    assert!(restored.state().attached);
}

/// An attach carries the request it answers onto the attachment's own event, so the site itself
/// says which request made it; a station's own attach names none.
#[test]
fn test_an_attach_records_the_request_it_answers_on_the_attached_event() {
    let mut site = Site::launched();
    let events = site
        .command(AttachStation {
            request: "req-1".to_string(),
            ..attach(D1, 0, 30)
        })
        .unwrap();
    assert_eq!(
        events,
        [StationEvent::StationAttached(StationAttached {
            request: "req-1".to_string(),
            ..match attached(1, 30) {
                StationEvent::StationAttached(event) => event,
                other => panic!("{other:?}"),
            }
        })]
    );
}
