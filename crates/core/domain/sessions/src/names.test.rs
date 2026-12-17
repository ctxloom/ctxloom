//! The session-name claim (D5 Q1): the OWNER'S RULING, not Go's. Committed
//! red and WITHHELD from implementation until the owner reviews them (the
//! brief of slice S4): `names.rs` holds only stubs.
//!
//! One claim stream per session name. A session takes its name first, on
//! its mint; the name is refused while another session holds it; a harp
//! never changes (S55); a removed session's name stays claimed.

use std::collections::BTreeMap;

use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Answer, Handled, Payload, Registry};
use coded_diagnostic::{Arg, Diagnostic};

use crate::{
    ClaimName, Claimed, NameClaimAggregate, NameClaimCommand, NameClaimEvent, NameClaimState,
    ReleaseName, Released, SessionRejection, NAMES_DOMAIN,
};

const HARP: &str = "amber-swift-owl";
const FIRST: &str = "5f0c7a52-1111-5111-8111-000000000001";
const SECOND: &str = "5f0c7a52-2222-5222-8222-000000000002";

type Said = (String, BTreeMap<String, String>);

/// The domain's rejection a typed refusal is, by its type.
fn refused(rejected: &angzarr_embedded::Rejected) -> SessionRejection {
    let typed = rejected
        .rejection::<angzarr_embedded::markup::TypedRefusal>()
        .expect("a typed refusal");
    SessionRejection::try_from(typed).expect("a refusal of this domain")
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

/// The event a page holds.
fn event_of(page: &angzarr_embedded::v1::EventPage) -> &angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

/// One name's claim stream over the kernel's in-memory store.
struct Claim {
    harness: Harness<crate::adapters::NameClaim<NameClaimAggregate>>,
}

impl Claim {
    fn new() -> Claim {
        let mut registry = Registry::new();
        crate::register_name_claim(&mut registry, NameClaimAggregate::default).unwrap();
        let cover = Cover {
            aggregate: NAMES_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([9; 16])),
            edition: None,
        };
        Claim {
            harness: Harness::new(registry, cover).with_samples(Samples::starting_at(100)),
        }
    }

    fn run(&mut self, command: impl Into<NameClaimCommand>) -> Result<Vec<NameClaimEvent>, Said> {
        let before = self.harness.pages().len();
        match self.harness.when(command).handled() {
            Ok(Answer::Accepted(Handled::Applied(_))) => Ok(self.harness.pages()[before..]
                .iter()
                .map(|page| NameClaimEvent::from_any(event_of(page)).expect("an event of ours"))
                .collect()),
            Ok(Answer::Refused(rejected)) => Err(said(&refused(&rejected))),
            other => panic!("not a rejection: {other:?}"),
        }
    }

    fn state(&self) -> NameClaimState {
        self.harness.state().state().clone()
    }

    fn pages(&self) -> usize {
        self.harness.pages().len()
    }
}

fn claim(session: &str) -> ClaimName {
    ClaimName {
        project_id: "calm-otter".to_string(),
        harp: HARP.to_string(),
        session: session.to_string(),
    }
}

fn release(session: &str) -> ReleaseName {
    ReleaseName {
        session: session.to_string(),
    }
}

/// D5 Q1: a free name is claimed by the first session to ask.
#[test]
fn a_free_name_is_claimed_by_the_first_session_to_ask() {
    let mut names = Claim::new();
    let events = names.run(claim(FIRST)).unwrap();
    assert_eq!(
        events,
        [NameClaimEvent::Claimed(Claimed {
            project_id: "calm-otter".to_string(),
            harp: HARP.to_string(),
            session: FIRST.to_string(),
        })]
    );
    let state = names.state();
    assert_eq!(state.session, FIRST);
    assert_eq!(state.harp, HARP);
    assert!(state.claimed);
}

/// D5 Q1, plan S4 "a name already claimed is refused (`session-names-taken`)".
/// The code is the crate's name then `names-taken` (`sessions-names-taken`):
/// see the report's questions.
#[test]
fn a_name_another_session_holds_is_refused_names_taken_and_nothing_is_recorded() {
    let mut names = Claim::new();
    names.run(claim(FIRST)).unwrap();
    let before = names.pages();
    let refusal = names.run(claim(SECOND)).unwrap_err();
    assert_eq!(
        refusal,
        said(&SessionRejection::NamesTaken {
            harp: HARP.to_string()
        })
    );
    assert_eq!(refusal.0, "sessions-names-taken");
    assert_eq!(names.pages(), before);
    assert_eq!(names.state().session, FIRST, "the holder keeps it");
}

/// The holder asking again (a retry of the mint) changes nothing.
#[test]
fn the_holder_asking_again_records_nothing() {
    let mut names = Claim::new();
    names.run(claim(FIRST)).unwrap();
    let before = names.pages();
    assert!(names.run(claim(FIRST)).unwrap().is_empty());
    assert_eq!(names.pages(), before);
}

/// D5 Q1, "rename ... frees the old name": a release by the holder frees it,
/// and another session may then claim it.
#[test]
fn a_released_name_is_free_for_another_session() {
    let mut names = Claim::new();
    names.run(claim(FIRST)).unwrap();
    let events = names.run(release(FIRST)).unwrap();
    assert_eq!(events, [NameClaimEvent::Released(Released {})]);
    assert_eq!(names.state().session, "");
    names.run(claim(SECOND)).unwrap();
    assert_eq!(names.state().session, SECOND);
}

/// Only the holder gives a name back; a rename of another session must not free
/// a name it never held.
#[test]
fn a_release_by_a_session_that_does_not_hold_the_name_is_refused() {
    let mut names = Claim::new();
    names.run(claim(FIRST)).unwrap();
    assert_eq!(
        names.run(release(SECOND)).unwrap_err(),
        said(&SessionRejection::NotHolder {
            harp: HARP.to_string()
        })
    );
    assert_eq!(names.state().session, FIRST);
}

/// Releasing a name nobody holds, including one already released, is refused.
#[test]
fn a_release_of_a_name_nobody_holds_is_refused() {
    let mut names = Claim::new();
    assert_eq!(
        names.run(release(FIRST)).unwrap_err(),
        said(&SessionRejection::NoClaim)
    );
    names.run(claim(FIRST)).unwrap();
    names.run(release(FIRST)).unwrap();
    assert_eq!(
        names.run(release(FIRST)).unwrap_err(),
        said(&SessionRejection::NoClaim),
        "a name once released is held by nobody"
    );
}

/// The claim state survives its wire form.
#[test]
fn the_claim_state_round_trips_through_its_wire_form() {
    let mut names = Claim::new();
    names.run(claim(FIRST)).unwrap();
    let state = names.state();
    let wire = sessions_proto::names::state::v1::NameClaimState::from(state.clone());
    assert_eq!(NameClaimState::try_from(wire).unwrap(), state);
}

/// Slice 2 B3/re-root: the claim's root is the name's, a session's stream
/// root, so a name is unique because a stream is.
#[test]
fn the_claim_stream_is_rooted_on_the_sessions_name() {
    let name = crate::SessionName::new("calm-otter", HARP).unwrap();
    assert_eq!(
        name.root(),
        crate::SessionName::new("calm-otter", HARP).unwrap().root()
    );
    assert_ne!(
        name.root(),
        crate::SessionName::new("calm-otter", "brisk-copper-moth")
            .unwrap()
            .root(),
        "per name"
    );
    assert_ne!(
        name.root(),
        crate::SessionName::new("brisk-tall-oak", HARP)
            .unwrap()
            .root(),
        "per project"
    );
    // UUIDv5: version nibble 5, RFC 4122 variant.
    assert_eq!(name.root().value[6] >> 4, 5);
    assert_eq!(name.root().value[8] >> 6, 0b10);
}

/// A snapshot of the claim resumes as the claim the fold made.
#[test]
fn a_claim_restored_from_its_snapshot_is_the_claim_the_fold_made() {
    use angzarr_embedded::markup::Snapshots;
    let mut names = Claim::new();
    names.run(claim(FIRST)).unwrap();
    names.run(release(FIRST)).unwrap();
    names.run(claim(SECOND)).unwrap();
    let folded = names.harness.state();
    assert_eq!(folded.state().session, SECOND);
    let anchor = folded.snapshot().expect("a claimed name offers a snapshot");
    let mut restored = NameClaimAggregate::default();
    crate::name_claims::NameClaim::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}

/// The holder a `Claimed` records is the session's stream root in its
/// hyphenated form, so a policy reacting to the claim addresses the holder's
/// stream from the event alone.
#[test]
fn the_claimed_holder_is_the_sessions_stream_root() {
    let name = crate::SessionName::new("calm-otter", HARP).unwrap();
    let mut names = Claim::new();
    names.run(claim(&name.uid())).unwrap();
    let holder = uuid::Uuid::parse_str(&names.state().session).unwrap();
    assert_eq!(holder.as_bytes(), &name.root().value[..]);
}
